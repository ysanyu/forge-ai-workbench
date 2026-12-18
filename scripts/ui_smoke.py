#!/usr/bin/env python3
"""UI 冒烟：桩掉 Tauri 的 IPC，把 dist 当成真应用跑起来截图。

为什么要这一层：Tauri 的所有能力都收口在 `window.__TAURI_INTERNALS__.invoke`，
把这一层换成假数据，界面就能在普通浏览器里完整跑起来。改一次 UI 跑一遍脚本，
不用打包、不用装 app，也不用手点十几下。

跑法：
    npm run build
    /Users/ysanyu/.workbuddy/binaries/python/envs/default/bin/python scripts/ui_smoke.py

产物：.workbuddy/smoke/*.png（不进版本库）

桩里 check_update 固定返回「有新版本」，所以启动 2.5 秒后自动弹窗这条路
也会被一起验证到——不用特意去点菜单。
"""

import json
import sys
import threading
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parent.parent
DIST = ROOT / "dist"
OUT = ROOT / ".workbuddy" / "smoke"

# 桩数据只覆盖首屏渲染真正会调的几条命令；其余返回 null，
# 让前端走自己的兜底分支（这正是要验证的：桩不全也不能白屏）。
STUB = r"""
(() => {
  const callbacks = new Map();
  const listeners = {};
  let nextId = 1;
  try {
    Object.defineProperty(navigator, "clipboard", {
      value: { writeText: async (t) => { window.__copiedText = String(t); } },
      configurable: true,
    });
  } catch (e) {}

  // UI 页面画廊的桩数据：第一页有图，第二页故意没有图（验证兜底占位）
  let uiPages = [
    { name: "首页", id: "sec-home", note: "375x812，顶部通栏 + 任务列表", image: "pages/01-home.png", width: 375, height: 812, status: "done", updatedAt: "12/10 16:03", report: "page-首页.md" },
    { name: "分类", id: "sec-cate", note: "375x812，二级导航 + 商品栅格", image: "", width: 375, height: 812, status: "todo", updatedAt: "", report: "", state: "初始状态", basePage: "分类" },
    { name: "详情页", id: "sec-detail", note: "375x812，图文详情 + 底部操作栏", image: "pages/03-detail.png", width: 375, height: 812, status: "modified", updatedAt: "12/10 16:20", report: "page-详情页.md" },
    { name: "我的", id: "sec-mine", note: "375x812，资料卡 + 设置项", image: "", width: 375, height: 812, status: "todo", updatedAt: "", report: "" },
  ];
  let uiStateStub = {
    hasAnalysis: true, hasReplica: true, kind: "lanhu", kindLabel: "蓝湖",
    link: "lanhuapp.com/web/#/item/project/stage?type=share", updatedAt: "12/10 16:03",
    analysisPath: "", replicaPath: "", durationMs: 32000,
  };
  // 代码 tab 桩：前后端文件、修改保存、新建、审查与 git 推送
  let codeFiles = {
    "frontend/src/App.vue": `<template>
  <div id="app">
    <h1>示例商城</h1>
    <p>共 {{ count }} 件商品</p>
  </div>
</template>

<script setup>
import { ref } from "vue";
const count = ref(12);
</script>`,
    "frontend/src/views/HomeView.vue": `<template><div class="home">首页</div></template>`,
    "frontend/src/StatusBar.jsx": `import React from "react";
export default function StatusBar() {
  return (
    <div className="status-bar" data-x="24">
      <svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none">
        <path d="M2 20h.01M7 20v-4m5 4v-8" stroke="currentColor" strokeWidth="2" />
      </svg>
      <span>{count + 12}</span>
    </div>
  );
}`,
    "backend/src/main.py": `from fastapi import FastAPI\n\napp = FastAPI()\n\n@app.get("/api/health")\ndef health():\n    return {"ok": True}\n`,
    "README.md": "# 示例商城\n\n桩数据项目\n",
    ".gitignore": "node_modules/\n.forge/\ndist/\n",
  };
  let gitRemote = "";
  let gitPushCount = 0;
  let codeReviewReports = [];
  let reviewReportSeq = 0;

  const PNG_DATA = "data:image/svg+xml;charset=utf-8," + encodeURIComponent(
    '<svg xmlns="http://www.w3.org/2000/svg" width="375" height="812">' +
    '<rect width="375" height="812" fill="#f4f6fa"/>' +
    '<rect width="375" height="72" fill="#3a5bd9"/>' +
    '<text x="20" y="45" fill="#fff" font-size="18" font-family="sans-serif">示例商城</text>' +
    '<rect x="16" y="92" width="343" height="120" rx="12" fill="#fff"/>' +
    '<rect x="32" y="112" width="180" height="16" rx="8" fill="#3a5bd9" opacity=".8"/>' +
    '<rect x="32" y="140" width="260" height="10" rx="5" fill="#c9d3e6"/>' +
    '<rect x="32" y="160" width="220" height="10" rx="5" fill="#dfe6f2"/>' +
    '<rect x="16" y="228" width="166" height="150" rx="12" fill="#fff"/>' +
    '<rect x="193" y="228" width="166" height="150" rx="12" fill="#fff"/>' +
    '<rect x="32" y="352" width="343" height="72" rx="12" fill="#fff"/>' +
    '<rect x="32" y="440" width="343" height="72" rx="12" fill="#fff"/>' +
    '</svg>'
  );

  const PROJECT_KIND = (() => {
    try { return localStorage.getItem("__mockProjectKind") || "pc"; } catch (_) { return "pc"; }
  })();
  const PROJECT = {
    name: "示例商城", kind: PROJECT_KIND,
    frontend: PROJECT_KIND === "minigame" ? "phaser" : "react",
    ui: PROJECT_KIND === "minigame" ? "none" : "antd",
    backend: PROJECT_KIND === "minigame" ? "none" : "node", database: PROJECT_KIND === "minigame" ? "" : "mysql",
    ...(PROJECT_KIND === "minigame" ? { orientation: "landscape" } : {}),
    description: "桩数据：验证主界面渲染", session_id: "", created_at: "2026-12-01T10:00:00Z",
    path: "/Users/demo/Projects/shop", tapd_workspace_id: "", tapd_workspace_name: "",
    pinned: false,
  };
  // 第二个项目用于验证「录制是全局状态，切项目不丢高亮」
  const PROJECT2 = {
    ...PROJECT, name: "示例工具", created_at: "2026-11-01T10:00:00Z",
    path: "/Users/demo/Projects/tool", description: "桩数据：切换项目录制测试",
  };

  function todoStateStub() {
    const todos = JSON.parse(JSON.stringify(window.__todos || []));
    const counts = { all: todos.length, todo: 0, running: 0, done: 0, failed: 0, selected: 0, categories: {} };
    for (const t of todos) {
      const st = t.status || "todo";
      if (st === "running" || st === "done" || st === "failed") counts[st] += 1;
      else counts.todo += 1;
      if (t.selected && (st === "todo" || st === "failed")) counts.selected += 1;
      const c = ["feature", "tool", "bugfix", "optimize"].includes(t.category) ? t.category : "feature";
      counts.categories[c] = (counts.categories[c] || 0) + 1;
    }
    return { todos, counts, localOnly: true };
  }
  function mock(cmd, args) {
    switch (cmd) {
      case "bootstrap":
        return {
          activeProject: null, lastProjectDir: null, defaultProjectDir: "/Users/demo/Projects",
          claudeBin: "/opt/homebrew/bin/claude", model: "claude-sonnet-4-6", claudeOk: true,
          tapdConfigured: false, tapdNick: "", tapdWorkspaceId: "", tapdWorkspaceName: "",
          tapdFilter: null, uiLanhuConfigured: false, uiCodesignConfigured: false,
          uiFigmaMode: "remote", theme: "light",
          recordingShortcut: "CommandOrControl+Alt+R",
          wechatDevtoolsPath: "/Applications/wechatwebdevtools.app/Contents/MacOS/cli",
          hbuilderxPath: "/Applications/HBuilderX.app/Contents/MacOS/cli",
        };
      case "detect_developer_tools":
        window.__detectCalls = (window.__detectCalls || 0) + 1;
        return {
          wechatDevtoolsPath: "/Applications/wechatwebdevtools.app/Contents/MacOS/cli",
          hbuilderxPath: "/Applications/HBuilderX.app/Contents/MacOS/cli",
        };
      case "update_settings":
        window.__updateSettingsCalls = window.__updateSettingsCalls || [];
        window.__updateSettingsCalls.push(args);
        return { model: null, claudeBin: null, theme: "light" };
      case "recording_permission":
        window.__recordingPermissionCalls = (window.__recordingPermissionCalls || 0) + 1;
        return { granted: window.__recordingPermissionGranted !== false, platform: "macos" };
      case "recording_countdown":
        window.__recordingCountdownCalls = (window.__recordingCountdownCalls || 0) + 1;
        window.__recordingCountdownStatus = "running";
        return { waitMs: window.__recordingCountdownWait || 60 };
      case "recording_countdown_status":
        return window.__recordingCountdownStatus || "running";
      case "recording_countdown_cancel":
        window.__recordingCountdownStatus = "cancelled";
        return null;
      case "tray_set_recording":
        window.__trayRecording = args;
        (window.__trayRecordingHistory = window.__trayRecordingHistory || []).push(args);
        return null;
      case "show_main_window":
        window.__showMainWindowCalls = (window.__showMainWindowCalls || 0) + 1;
        return null;
      case "open_screen_recording_settings":
        window.__screenSettingsOpened = (window.__screenSettingsOpened || 0) + 1;
        return null;
      case "launch_developer_tools":
        window.__devtoolsLaunches = window.__devtoolsLaunches || [];
        window.__devtoolsLaunches.push({ project: args.project, platform: args.platform ?? null });
        if (PROJECT.kind === "uniapp") {
          const labels = {
            "mp-weixin": "微信小程序", h5: "H5 浏览器", "app-android": "Android 真机 / 模拟器",
            "app-ios": "iOS 真机 / 模拟器", "mp-alipay": "支付宝小程序", "mp-toutiao": "抖音小程序",
          };
          const label = labels[args.platform] || "H5 浏览器";
          return {
            tool: "hbuilderx", target: "uniapp", platform: args.platform || "h5", platformLabel: label,
            path: "/Applications/HBuilderX.app/Contents/MacOS/cli",
            note: `已打开 HBuilderX（项目：uniapp/，目标平台：${label}）。请在 HBuilderX 中运行`,
          };
        }
        return {
          tool: "wechat-devtools", target: "miniprogram", platform: "", platformLabel: "微信开发者工具",
          path: "/Applications/wechatwebdevtools.app/Contents/MacOS/cli",
          note: "已打开微信开发者工具（项目：miniprogram/）",
        };
      case "list_projects": {
        try {
          const raw = localStorage.getItem("__mockProjects");
          if (raw) return JSON.parse(raw);
        } catch (e) {}
        return [PROJECT, PROJECT2];
      }
      case "plan_architecture":
        window.__lastPlanArgs = args;
        return { summary: "小游戏规划", pages: [{ name: "首页", blocks: ["开始按钮"] }], source: "claude", note: "" };
      case "generate_project":
        window.__lastGenerateArgs = args;
        return {
          ...PROJECT, kind: args.opts.kind, frontend: args.opts.frontend, ui: args.opts.ui,
          orientation: args.opts.orientation || "", name: args.opts.name,
          path: "/Users/demo/Projects/" + args.opts.name,
        };
      case "plugin:dialog|open":
        window.__openDialogArgs = args;
        if (Array.isArray(window.__openDialogPaths)) return window.__openDialogPaths;
        return window.__openDialogPath || "/Users/demo/Projects/game-import";
      case "detect_project":
        window.__detectProjectPath = args.path;
        return {
          kind: "minigame", frontend: "godot", ui: "none", backend: "none", database: "",
          orientation: "portrait", evidence: ["发现 project.godot，视口 540×960（竖屏）"], specs: [],
        };
      case "project_specs":
        return { files: [], skills: 0, summary: "" };
      case "import_project":
        window.__lastImportArgs = args;
        return {
          ...PROJECT, name: "game-import", kind: args.kind || "minigame", frontend: "godot",
          ui: "none", orientation: args.orientation || "", path: args.path,
        };
      // 首屏的「先装 Claude CLI」引导条依赖这条，返回 null 会直接抛错
      case "claude_status":
        return { installed: true, path: "/opt/homebrew/bin/claude", version: "2.0.14", installCmd: "" };

      // ---- 小游戏玩法设计卡 ----
      case "game_design_read":
        window.__gameDesignProject = args.project;
        return {
          content: window.__gameDesignContent || "# 示例玩法设计卡\n\n## 1. 核心循环\n- 开始界面 → 核心玩法 → 结算\n",
          fromTemplate: !window.__gameDesignContent,
        };
      case "game_design_save":
        window.__gameDesignSaved = args.content;
        window.__gameDesignContent = args.content;
        return { content: args.content, fromTemplate: false };

      // ---- 小游戏素材 / 动画 ----
      case "game_assets_state": {
        window.__gameAssetsProject = args.project;
        if (!window.__gameAssetsState) {
          window.__gameAssetsState = {
            engine: "phaser", engineLabel: "Phaser", assetDir: "frontend/public/assets", runtimePrefix: "assets/",
            files: [
              { file: "hero.png", name: "hero.png", kind: "image", kindLabel: "图片", autoKind: "image", size: 2048, width: 64, height: 64, role: "", animation: "", frameWidth: null, frameHeight: null, fps: null, note: "" },
              { file: "hero_walk.png", name: "hero_walk.png", kind: "spritesheet", kindLabel: "精灵图", autoKind: "spritesheet", size: 8192, width: 192, height: 48, role: "hero", animation: "idle:0-3", frameWidth: 48, frameHeight: 48, fps: 8, note: "占位" },
            ],
            totalBytes: 10240,
            issues: ["hero_walk.png：精灵图 frameWidth × frameHeight 无法整除 192×48"],
            warnings: ["hero_walk.png：文件体积较大（8.0 KB）"],
          };
        }
        return JSON.parse(JSON.stringify(window.__gameAssetsState));
      }
      case "game_assets_import": {
        window.__gameAssetsImportArgs = args;
        if (!window.__gameAssetsState) return { state: { engine: "phaser", engineLabel: "Phaser", assetDir: "frontend/public/assets", runtimePrefix: "assets/", files: [], totalBytes: 0, issues: [], warnings: [] }, imported: [], notes: [] };
        const st = window.__gameAssetsState;
        const imported = [];
        for (const src of args.paths || []) {
          const name = String(src).split(/[\\/]/).pop() || "asset";
          if (st.files.some((f) => f.file === name)) continue;
          st.files.push({ file: name, name, kind: "json", kindLabel: "JSON", autoKind: "json", size: 128, width: null, height: null, role: "", animation: "", frameWidth: null, frameHeight: null, fps: null, note: "" });
          st.totalBytes += 128;
          imported.push({ source: src, dest: name, kind: "json" });
        }
        return { state: JSON.parse(JSON.stringify(st)), imported, notes: imported.length ? ["同名但内容不同的文件已另存为新文件，不会覆盖"] : ["选中的文件已存在或内容相同，没有新增"] };
      }
      case "game_assets_save_meta": {
        window.__gameAssetsSavedMeta = { project: args.project, file: args.file, meta: args.meta };
        const st = window.__gameAssetsState;
        if (st) {
          const f = st.files.find((x) => x.file === args.file);
          if (f) {
            const m = args.meta || {};
            const labels = { spritesheet: "精灵图", skeleton: "骨骼 / 图集", image: "图片", model: "3D 模型", audio: "音频", font: "字体", json: "JSON", other: "其他" };
            f.kind = m.kind || f.autoKind;
            f.kindLabel = labels[f.kind] || "其他";
            f.role = m.role ?? "";
            f.animation = m.animation ?? "";
            f.frameWidth = m.frameWidth ?? null;
            f.frameHeight = m.frameHeight ?? null;
            f.fps = m.fps ?? null;
            f.note = m.note ?? "";
            st.issues = st.issues.filter((i) => !i.startsWith(args.file + "："));
          }
        }
        return JSON.parse(JSON.stringify(st));
      }

      // ---- 通用需求 / 验收卡 ----
      case "product_spec_read":
        window.__productSpecProject = args.project;
        return {
          content: window.__productSpecContent || "# 示例商城 · 需求 / 验收卡\n\n## 6. 验收清单（每次交付逐条确认）\n- [ ] 主流程能从入口完整走通\n",
          fromTemplate: !window.__productSpecContent,
        };
      case "product_spec_save":
        window.__productSpecSaved = args.content;
        window.__productSpecContent = args.content;
        return { content: args.content, fromTemplate: false };

      // ---- 原型页 ----
      case "prototype_state":
        return {
          exists: true, sourceKind: "url", sourceLabel: "axhub.im/pro/352f658f0bfb8682",
          updatedAt: "12/10 16:46", previewPath: "prototype/index.html",
          replicaAt: "", durationMs: 12400, pageCount: 21,
        };
      case "prototype_clues":
        return { clues: window.__protoClues || [] };
      case "prototype_tags":
        return window.__protoTags || [];
      case "prototype_tags_save":
        window.__protoTagsSaved = args.tags;
        window.__protoTags = args.tags;
        return args.tags;
      case "prototype_skeleton_state":
        return window.__protoSkeleton || null;
      case "prototype_skeleton_save":
        window.__protoSkeleton = args.skeleton;
        return null;
      case "prototype_page_task": {
        const raw = args.channel;
        const chId = typeof raw === "number" ? raw
          : typeof raw === "string" ? Number(String(raw).split(":").pop())
          : (raw && raw.id);
        const send = (i, message) => {
          const fn = callbacks.get(chId);
          if (fn) fn({ index: i, message });
        };
        setTimeout(() => send(0, { type: "notice", message: "Claude 正在重试这一页…" }), 30);
        setTimeout(() => send(1, { type: "tool", name: "Edit" }), 60);
        setTimeout(() => send(2, { type: "text", text: "这一页已补全。" }), 100);
        return new Promise((resolve) => setTimeout(() => resolve({
          exists: true, sourceLabel: "axhub.im/pro/352f658f0bfb8682", updatedAt: "12/11 22:00",
          previewPath: "prototype/index.html", pageCount: 5,
        }), 200));
      }
      case "read_prototype_html":
        window.__htmlReads = (window.__htmlReads || 0) + 1;
        if (window.__protoPagedHtml) return window.__protoPagedHtml;
        // 一段手机端原型，用来确认 iframe 预览区与底部指令条的位置关系
        return `<!doctype html><html><head><meta charset="utf-8"><style>
          body{margin:0;background:#eef1f6;font:14px/1.6 -apple-system,"PingFang SC",sans-serif;color:#1a1f2b}
          .ph{max-width:340px;margin:0 auto;min-height:600px;background:#fff;border-radius:18px;overflow:hidden}
          .hd{padding:14px 16px;text-align:center;font-weight:600;border-bottom:1px solid #eef1f6}
          .hero{margin:14px;padding:18px;border-radius:14px;color:#fff;background:linear-gradient(135deg,#4b6cf5,#6d8cff)}
          .hero h3{margin:0 0 6px;font-size:17px} .hero p{margin:0;opacity:.85;font-size:12px}
          .hero span{display:inline-block;margin-top:12px;padding:5px 12px;background:#fff;color:#3a5bd9;border-radius:99px;font-size:12px}
          .sec{margin:0 14px 12px} .sec h4{margin:0 0 8px;font-size:13px;display:flex;justify-content:space-between;color:#1a1f2b}
          .sec h4 em{font-style:normal;color:#9aa3b5;font-weight:400;font-size:11px}
          .card{border:1px solid #eef1f6;border-radius:10px;padding:10px 12px;margin-bottom:8px;font-size:12px;display:flex;justify-content:space-between}
          .tag{color:#3a5bd9;background:#eef2ff;border-radius:4px;padding:1px 6px;font-size:11px}
          .tabbar{display:flex;border-top:1px solid #eef1f6;padding:8px 0;font-size:11px;color:#9aa3b5;text-align:center}
          .tabbar div{flex:1} .tabbar .on{color:#3a5bd9}
        </style></head><body><div class="ph">
          <div class="hd">首页</div>
          <div class="hero"><h3>测试项目</h3><p>第 1 项 · 需求评审进行中</p><span>查看第二期</span></div>
          <div class="sec"><h4>本周任务 <em>3 个条目</em></h4>
            <div class="card"><span>条目 1-1</span><span class="tag">进行中</span></div>
            <div class="card"><span>条目 1-2</span><span class="tag">待开始</span></div>
            <div class="card"><span>条目 1-3</span><span class="tag">已完成</span></div>
          </div>
          <div class="sec"><h4>内容列表 <em>共 3 条</em></h4>
            <div class="card"><span>条目 1-1 · 基础框架</span><span>›</span></div>
            <div class="card"><span>条目 1-2 · 数据展示</span><span>›</span></div>
            <div class="card"><span>条目 1-3 · 交互反馈</span><span>›</span></div>
          </div>
          <div class="tabbar"><div class="on">首页</div><div>分类</div><div>消息</div><div>我的</div></div>
        </div></body></html>`;
      case "prototype_versions":
        return [
          { id: "20261210-164600-000", createdAt: "2026-12-10 16:46:00", label: "导入原型", size: 119000 },
          { id: "20261210-170000-000", createdAt: "2026-12-10 17:00:00", label: "对话修改", size: 120500 },
        ];
      case "read_prototype_version":
        return `<!doctype html><html><head><meta charset="utf-8"></head>
          <body style="margin:0;display:flex;align-items:center;justify-content:center;height:100vh;
            font:16px/1.6 -apple-system,'PingFang SC',sans-serif;background:#f4f6fa;color:#1a1f2b">
            <div style="text-align:center"><div style="font-size:28px;margin-bottom:8px">🕘</div>
            <b>历史版本预览</b><p style="color:#8a93a6;font-size:13px">这是 ${args.id} 的存档内容</p></div>
          </body></html>`;
      case "prototype_edit": {
        window.__lastProtoEdit = args.instruction;
        const raw = args.channel;
        const chId = typeof raw === "number" ? raw
          : typeof raw === "string" ? Number(String(raw).split(":").pop())
          : (raw && raw.id);
        const send = (i, message) => {
          const fn = callbacks.get(chId);
          if (fn) fn({ index: i, message });
        };
        // 模拟 Claude 先分析需求再输出子任务（<<<TASKS>>>），而不是前端按句子硬拆
        const tasks = window.__protoEditTasks || (
          String(args.instruction || "").includes("搜索框")
            ? ["增加搜索框", "主色改为橙色"]
            : String(args.instruction || "").includes("分页")
            ? ["列表分页", "补充空状态"]
            : ["按需求调整原型"]
        );
        setTimeout(() => send(0, { type: "thinking", text: "梳理页面结构，再决定怎么改。".repeat(30) }), 60);
        setTimeout(() => send(1, { type: "text", text: `<<<TASKS>>>${JSON.stringify(tasks)}<<<END>>>\n` }), 100);
        setTimeout(() => send(2, { type: "tool", name: "Edit" }), 140);
        setTimeout(() => send(3, { type: "text", text: "原型已按指令修改。" }), 180);
        setTimeout(() => send(4, { type: "result", text: "原型已按指令修改。" }), 240);
        // 模拟 Claude 在回复末尾提炼出的线索，前端应在修改完成后重新拉一次并展示
        window.__protoClues = [
          {
            id: "c0", createdAt: "2026-12-13 19:00",
            source: "旧要求",
            text: "旧线索：首页保持两列",
            page: "首页", applied: true,
          },
          {
            id: "c1", createdAt: "2026-12-13 20:00",
            source: "把首页卡片改成三列",
            text: "首页卡片改为 **三列**，主色用 `#f97316`，==不要加搜索框==",
            page: "首页", applied: true,
          },
        ];
        const delay = window.__protoEditDelay || 280;
        window.__protoEditResolved = false;
        return new Promise((resolve) => setTimeout(() => {
          window.__protoEditResolved = true;
          resolve({
            exists: true, sourceLabel: "axhub.im/pro/352f658f0bfb8682", updatedAt: "12/11 22:00",
            previewPath: "prototype/index.html", pageCount: 5,
          });
        }, delay));
      }

      // ---- 对话：模拟流式思考 / 正文，验证码字机与自动收起 ----
      case "save_paste_image":
        return {
          path: `/Users/demo/Projects/shop/.forge/paste/paste-stub.${args.ext || "png"}`,
          name: `paste-stub.${args.ext || "png"}`,
          bytes: 1234,
        };
      case "chat": {
        window.__lastChatPrompt = args.prompt;
        const raw = args.channel;
        const chId = typeof raw === "number" ? raw
          : typeof raw === "string" ? Number(String(raw).split(":").pop())
          : (raw && raw.id);
        const cb = callbacks.get(chId);
        const think = "先确认项目结构和现有页面，再决定改哪里。".repeat(32);
        const reply = "已经改好了：首页标题换成深色卡片风格，任务列表按状态分组，并补上了空状态。你可以切到预览页确认效果。";
        if (cb) {
          const send = (i, message) => {
            const fn = callbacks.get(chId);
            // Channel 回调收 { index, message }，index 必须从 0 递增
            if (fn) fn({ index: i, message });
          };
          setTimeout(() => send(0, { type: "thinking", text: think }), 80);
          setTimeout(() => send(1, { type: "tool", name: "Read" }), 160);
          setTimeout(() => send(2, { type: "tool", name: "Edit" }), 240);
          setTimeout(() => send(3, { type: "text", text: reply }), 320);
          setTimeout(() => send(4, { type: "result", text: reply, sessionId: "stub-session" }), 420);
        }
        // 必须等 result 之后再 resolve，才能模拟真实 invoke 在整段对话结束后才返回
        return new Promise((resolve) => setTimeout(() => resolve({ sessionId: "stub-session" }), 450));
      }

      // ---- 代码 tab ----
      case "code_tree":
        return Object.keys(codeFiles).sort();
      case "code_read":
        if (!(args.rel in codeFiles)) {
          return Promise.reject(new Error("文件不存在: " + args.rel));
        }
        return codeFiles[args.rel];
      case "code_write":
        codeFiles[args.rel] = args.content;
        window.__lastCodeWrite = { project: args.project, rel: args.rel, content: args.content };
        return String(args.content || "").length;
      case "code_create":
        if (args.rel in codeFiles) {
          return Promise.reject(new Error("文件已存在: " + args.rel));
        }
        codeFiles[args.rel] = "";
        window.__lastCodeCreate = { project: args.project, rel: args.rel };
        return args.rel;
      case "code_rename": {
        const oldRel = args.rel;
        const parent = oldRel.includes("/") ? oldRel.slice(0, oldRel.lastIndexOf("/") + 1) : "";
        const newRel = parent + args.newName;
        Object.keys(codeFiles).forEach((k) => {
          if (k === oldRel || k.startsWith(oldRel + "/")) {
            codeFiles[newRel + k.slice(oldRel.length)] = codeFiles[k];
            delete codeFiles[k];
          }
        });
        window.__lastCodeRename = { project: args.project, rel: oldRel, newRel };
        return newRel;
      }
      case "code_delete": {
        Object.keys(codeFiles).forEach((k) => {
          if (k === args.rel || k.startsWith(args.rel + "/")) delete codeFiles[k];
        });
        window.__lastCodeDelete = { project: args.project, rel: args.rel };
        return null;
      }
      case "code_reveal":
        window.__lastCodeReveal = { project: args.project, rel: args.rel };
        return null;
      case "terminal_open":
        window.__lastTerminalOpen = { project: args.project };
        return { sessionId: 7, shell: "zsh", cwd: args.project, reused: false };
      case "terminal_input":
        window.__terminalInputs = window.__terminalInputs || [];
        window.__terminalInputs.push({ project: args.project, data: args.data });
        return null;
      case "terminal_exec":
        window.__terminalExecs = window.__terminalExecs || [];
        window.__terminalExecs.push({ project: args.project, command: args.command });
        return null;
      case "terminal_stop":
        window.__lastTerminalStop = { project: args.project };
        return null;
      case "terminal_run_plan":
        return {
          dir: "frontend", manager: "npm", script: "dev", needInstall: true,
          installCommand: "npm install", startCommand: "npm run dev",
          command: 'cd "backend" && npm install && cd .. && cd "frontend" && npm install && npm run dev',
          note: "未检测到 frontend 依赖，先自动安装依赖再启动。 检测到 backend/ 后端工程，会先安装后端依赖；本按钮先启动前端开发服务。",
        };
      case "recording_default_dir":
        return "/Users/demo/Downloads";
      case "recording_start":
        window.__recordingActive = true;
        window.__recordingStartArgs = args;
        window.__recordingTempPath = "/Users/demo/Library/Application Support/com.forge.workbench/recordings/rec-20261215-140000.mov";
        return window.__recordingTempPath;
      case "recording_stop":
        window.__recordingActive = false;
        window.__recordingStopCount = (window.__recordingStopCount || 0) + 1;
        return {
          path: window.__recordingTempPath || "/Users/demo/Library/Application Support/com.forge.workbench/recordings/rec-20261215-140000.mov",
          size: 2048000, durationMs: 4200,
        };
      case "recording_save":
        window.__recordingSaved = { src: args.src, target: args.target };
        return args.target;
      case "plugin:dialog|save":
        window.__saveDialogArgs = args;
        return window.__savePath === undefined ? "/Users/demo/Downloads/forge-录制-测试.mov" : window.__savePath;
      case "code_git_info":
        return {
          isRepo: true,
          remote: gitRemote,
          branch: gitRemote ? "forge-dev" : "main",
          changes: 2,
          files: ["frontend/src/App.vue", "backend/src/main.py"],
        };
      // ---- 非小游戏项目验收 ----
      case "verify_project": {
        window.__verifyCount = (window.__verifyCount || 0) + 1;
        window.__lastVerify = { project: args.project };
        return window.__verifyReport || {
          ok: true, kind: "pc", kindLabel: "PC Web",
          checks: [
            { id: "gitignore", label: "Git 忽略规则", ok: true, detail: ".gitignore 存在且已忽略 .forge/" },
            { id: "build", label: "前端构建", ok: true, detail: "npm run build 通过，产物 frontend/dist/index.html（12.3 KB）" },
          ],
          issues: [], warnings: [], buildAttempted: true, buildCommand: "npm run build",
          verifiedAt: "2026-12-16 10:00:00", durationMs: 1500,
        };
      }
      case "verify_project_fix": {
        window.__verifyFixCount = (window.__verifyFixCount || 0) + 1;
        const raw = args.channel;
        const chId = typeof raw === "number" ? raw
          : typeof raw === "string" ? Number(String(raw).split(":").pop())
          : (raw && raw.id);
        const send = (i, message) => {
          const fn = callbacks.get(chId);
          if (fn) fn({ index: i, message });
        };
        setTimeout(() => send(0, { type: "notice", message: "第 1/2 轮：Claude 正在按验收问题修复项目（1 项问题）…" }), 30);
        setTimeout(() => send(1, { type: "tool", name: "Edit" }), 70);
        setTimeout(() => send(2, { type: "text", text: "已修复前端构建问题。" }), 110);
        const report = window.__verifyFixReport || (window.__verifyReport = {
          ok: true, kind: "pc", kindLabel: "PC Web",
          checks: [
            { id: "gitignore", label: "Git 忽略规则", ok: true, detail: ".gitignore 存在且已忽略 .forge/" },
            { id: "build", label: "前端构建", ok: true, detail: "npm run build 通过，产物 frontend/dist/index.html（12.3 KB）" },
          ],
          issues: [], warnings: [], buildAttempted: true, buildCommand: "npm run build",
          verifiedAt: "2026-12-16 10:01:00", durationMs: 1400,
        });
        return new Promise((resolve) => setTimeout(() => resolve({
          report, summary: "已修复前端构建问题，验收通过。", rounds: 1,
        }), 180));
      }
      case "code_preflight":
        return window.__preflight || {
          ok: true, gitignoreExists: true, sensitiveFiles: [], issues: [], checkedFiles: 5,
        };
      case "code_review": {
        const recheck = !!args.recheck;
        const verdict = window.__reviewVerdict || "PASS";
        const report = verdict === "PASS"
          ? "REVIEW_VERDICT: PASS\n## 审查结论\n- 结论：通过\n- 未发现敏感信息泄露阻断项\n\n## 1. 合规性\n未发现阻断性问题。\n\n## 2. 漏洞与 Bug\n未发现高危漏洞与明显 bug。\n\n## 3. 敏感信息泄露风险\n未发现敏感信息泄露；`.gitignore` 存在并包含 `.forge/`、`node_modules/`。"
          : "REVIEW_VERDICT: FAIL\n## 审查结论\n- 结论：需修复\n- 发现 1 个敏感信息泄露问题：`backend/src/main.py:8` 硬编码令牌\n\n## 1. 合规性\n未发现阻断性问题。\n\n## 2. 漏洞与 Bug\n未发现高危漏洞。\n\n## 3. 敏感信息泄露风险\n- 高危：`backend/src/main.py:8` 硬编码令牌，建议改为环境变量。";
        reviewReportSeq++;
        const time = `2026-12-15 10:30:${String(reviewReportSeq % 60).padStart(2, "0")}`;
        const label = recheck ? "复查报告" : "审查报告";
        const name = `${time} ${label}.md`;
        codeReviewReports.unshift({
          name, kind: recheck ? "recheck" : "review", title: `${time} ${label}`,
          time, passed: verdict === "PASS", content: report,
        });
        window.__lastCodeReview = { project: args.project, recheck, name };
        window.__lastReviewReportName = name;
        window.__codeReviewCount = (window.__codeReviewCount || 0) + 1;
        const raw = args.channel;
        const chId = typeof raw === "number" ? raw
          : typeof raw === "string" ? Number(String(raw).split(":").pop())
          : (raw && raw.id);
        const send = (i, message) => {
          const fn = callbacks.get(chId);
          if (fn) fn({ index: i, message });
        };
        setTimeout(() => send(0, { type: "thinking", text: "先看 .gitignore 和待提交文件，再重点扫描敏感信息。" }), 40);
        setTimeout(() => send(1, { type: "tool", name: "Read", input: "{}" }), 90);
        setTimeout(() => send(2, { type: "text", text: verdict === "PASS" ? "审查完成，未发现敏感信息泄露。" : "发现敏感信息泄露问题。" }), 140);
        setTimeout(() => send(3, { type: "result", text: report }), 180);
        return new Promise((resolve) => setTimeout(() => resolve(report), 210));
      }
      case "code_fix": {
        window.__codeFixCount = (window.__codeFixCount || 0) + 1;
        window.__lastCodeFix = { project: args.project, report: args.report || "" };
        codeFiles["backend/src/main.py"] += "\n# fixed by one-click repair\n";
        const raw = args.channel;
        const chId = typeof raw === "number" ? raw
          : typeof raw === "string" ? Number(String(raw).split(":").pop())
          : (raw && raw.id);
        const send = (i, message) => {
          const fn = callbacks.get(chId);
          if (fn) fn({ index: i, message });
        };
        setTimeout(() => send(0, { type: "thinking", text: "按报告移除硬编码令牌并复检 .gitignore。" }), 30);
        setTimeout(() => send(1, { type: "tool", name: "Edit", input: JSON.stringify({ file_path: "backend/src/main.py" }) }), 60);
        setTimeout(() => send(2, { type: "text", text: "已修复 backend/src/main.py 中的敏感信息。" }), 90);
        setTimeout(() => send(3, { type: "result", text: "已修复：移除硬编码令牌，更新 backend/src/main.py。" }), 120);
        return new Promise((resolve) => setTimeout(() => resolve("已修复：移除硬编码令牌，更新 backend/src/main.py。"), 150));
      }
      case "code_review_reports":
        return codeReviewReports.map(({ content, ...meta }) => meta);
      case "code_review_report_read": {
        const hit = codeReviewReports.find((r) => r.name === args.name);
        return hit ? hit.content : Promise.reject(new Error("报告不存在: " + args.name));
      }
      case "code_git_push": {
        window.__lastGitPush = {
          project: args.project, url: args.url || null, reviewReport: args.reviewReport || "",
        };
        gitPushCount++;
        window.__gitPushCount = gitPushCount;
        if (!String(args.reviewReport || "").includes("REVIEW_VERDICT: PASS")) {
          return Promise.reject(new Error("代码审查未通过，已阻止提交。"));
        }
        if (args.url) gitRemote = args.url;
        return {
          branch: "forge-dev",
          remote: gitRemote || "https://github.com/demo/shop.git",
          summary: "共 2 个文件：新增 1 / 修改 1；涉及 frontend/src/App.vue、backend/src/main.py",
          files: ["frontend/src/App.vue", "backend/src/main.py"],
          committed: true,
          commit: "abc1234",
        };
      }

      // ---- UI 设计页 ----
      case "ui_state":
        return uiStateStub;
      case "prototype_to_ui": {
        uiStateStub = {
          hasAnalysis: true, hasReplica: false, kind: "prototype", kindLabel: "原型",
          link: "prototype/index.html", updatedAt: "12/11 15:00",
          analysisPath: "", replicaPath: "", durationMs: 18000,
        };
        uiPages = [];
        const raw = args.channel;
        const chId = typeof raw === "number" ? raw
          : typeof raw === "string" ? Number(String(raw).split(":").pop())
          : (raw && raw.id);
        const cb = callbacks.get(chId);
        const send = (i, message) => cb && cb({ index: i, message });
        setTimeout(() => send(0, { type: "thinking", text: "识别原型的 hash 路由与页面结构。" }), 60);
        // 模拟产物边生成边落盘：先出 pages.json，再出第一页设计稿
        setTimeout(() => {
          uiPages = [
            { name: "首页", id: "home", route: "#/home", design: "", note: "375x812，原型首页", image: "", width: 375, height: 812, status: "todo", updatedAt: "", report: "" },
            { name: "分类", id: "category", route: "", target: '.bar [data-p="1"]', note: "375x812，分类列表", image: "", width: 375, height: 812, status: "todo", updatedAt: "", report: "" },
          ];
          send(1, { type: "tool", name: "Write", input: JSON.stringify({ file_path: ".forge/ui/pages.json", content: "[]" }) });
        }, 220);
        setTimeout(() => send(2, { type: "text", text: "已整理出首页与分类页。" }), 320);
        setTimeout(() => {
          if (uiPages[0]) uiPages[0].design = "designs/首页.html";
          send(3, { type: "tool", name: "Write", input: JSON.stringify({ file_path: ".forge/ui/designs/首页.html", content: "<html></html>" }) });
        }, 560);
        setTimeout(() => send(4, { type: "text", text: "已生成首页 UI 设计稿。" }), 660);
        const delay = Number(window.__protoToUiDelay) || 1200;
        return new Promise((resolve) => setTimeout(() => resolve(uiStateStub), delay));
      }
      case "ui_preview_start":
        // 相对路径：冒烟服务器会返回一个静态页面，验证 VSCode 风格预览窗口
        return { url: "preview-demo.html", port: 5173, dir: "/tmp/demo/frontend" };
      case "ui_preview_stop": return null;
      case "ui_pages": return uiPages;
      case "ui_page_image": return PNG_DATA;
      case "ui_save_page_image": {
        const i = Number(args.index) || 0;
        if (uiPages[i]) {
          uiPages[i].image = "pages/uploaded.png";
          uiPages[i].status = "todo";
        }
        return uiPages;
      }
      case "ui_page_task": {
        window.__lastUiPageTask = {
          project: args.project, index: Number(args.index) || 0,
          mode: args.mode, instruction: args.instruction || "",
        };
        const raw = args.channel;
        const chId = typeof raw === "number" ? raw
          : typeof raw === "string" ? Number(String(raw).split(":").pop())
          : (raw && raw.id);
        const cb = callbacks.get(chId);
        const send = (i, message) => cb && cb({ index: i, message });
        // 足够长的思考和正文，验证进度面板内部滚动也始终显示最新内容
        const uiThink = "先看这一页的分析与截图。".repeat(36);
        const uiReply = "已按这一页完成改动，保持与其他页面一致的间距和品牌色。".repeat(24);
        setTimeout(() => send(0, { type: "thinking", text: uiThink }), 80);
        setTimeout(() => send(1, { type: "tool", name: "Read", input: "{}" }), 150);
        setTimeout(() => send(2, { type: "tool", name: "Edit", input: "{\"file_path\":\"src/views/CategoryView.vue\"}" }), 220);
        setTimeout(() => send(3, { type: "text", text: uiReply }), 300);
        setTimeout(() => send(4, { type: "result", text: uiReply, sessionId: "stub-session" }), 360);
        const i = Number(args.index) || 0;
        if (uiPages[i]) {
          uiPages[i].status = args.mode === "modify" ? "modified" : "done";
          uiPages[i].updatedAt = "12/11 14:00";
        }
        const uiDelay = window.__uiPageTaskDelay || 420;
        return new Promise((resolve) => setTimeout(() => resolve({
          hasAnalysis: true, hasReplica: true, kind: "lanhu", kindLabel: "蓝湖",
          link: "lanhuapp.com/web/#/item/project/stage?type=share", updatedAt: "12/11 14:00",
          analysisPath: "", replicaPath: "", durationMs: 32000,
        }), uiDelay));
      }
      case "ui_page_design":
        return `<!doctype html><html><head><meta charset="utf-8">
          <style>:root{--ink:#1b2130;--muted:#7b8499;--brand:#3a5bd9;--line:#e6eaf2}
          body{margin:0;background:#eef1f7;color:var(--ink);font:14px/1.6 -apple-system,"PingFang SC",sans-serif}
          .ui{max-width:340px;min-height:480px;margin:20px auto;background:#fff;border-radius:20px;padding:20px;box-shadow:0 12px 30px rgba(31,42,70,.12)}
          h2{margin:0 0 6px;font-size:20px} .meta{color:var(--muted);font-size:12px}
          .card{margin-top:14px;padding:14px;border:1px solid var(--line);border-radius:14px;display:flex;gap:10px;align-items:center}
          .dot{width:36px;height:36px;border-radius:12px;background:#eef2ff;color:var(--brand);display:grid;place-items:center}
          .dot svg{width:18px;height:18px}</style>
          </head><body><div class="ui"><div class="meta">UI 设计稿 · 按项目规范重绘</div><h2>租赁首页</h2>
          <div class="card"><span class="dot"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-label="首页"><path d="M3 10.5 12 3l9 7.5"/><path d="M5 9.5V21h14V9.5"/><path d="M9 21v-6h6v6"/></svg></span><div><b>统一 8pt 栅格</b><div class="meta">标准卡片 · 12px 圆角 · 轻阴影</div></div></div>
          <div class="card"><span class="dot"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-label="搜索"><circle cx="11" cy="11" r="7"/><path d="m20 20-3.5-3.5"/></svg></span><div><b>真实图标资产</b><div class="meta">Lucide 本地 SVG 切图，不使用 emoji</div></div></div>
          </div></body></html>`
      case "ui_redesign": {
        uiPages.forEach((p) => { if (!p.design) p.design = `designs/${p.name}.html`; });
        const raw = args.channel;
        const chId = typeof raw === "number" ? raw
          : typeof raw === "string" ? Number(String(raw).split(":").pop())
          : (raw && raw.id);
        const cb = callbacks.get(chId);
        const send = (i, message) => cb && cb({ index: i, message });
        setTimeout(() => send(0, { type: "thinking", text: "按 4/8pt 栅格和项目组件规范重绘。" }), 60);
        setTimeout(() => send(1, { type: "text", text: "已生成 UI 设计稿。" }), 140);
        return new Promise((resolve) => setTimeout(() => resolve(uiStateStub), 260));
      }
      case "ui_read_analysis": return "## 页面结构\n顶部通栏 + 左侧三级导航 + 内容区卡片栅格。\n\n## 组件与配色\n- 按钮（主/次/文字三态）、输入框、标签、表格、空状态。\n- 主色 ==#3a5bd9==，错误色 #d93a3a，背景 #f4f6fa。\n\n落地建议：落到 Vue3 + 项目现有组件库，保留视觉层次但复用已有 Button/Input，不照搬蓝湖标注的绝对像素。";
      case "ui_replicate": {
        // 模拟流式写入：往 channel 推 tool 事件，前端据此渲染码字机
        const raw = args.channel;
        const chId = typeof raw === "number" ? raw
          : typeof raw === "string" ? Number(String(raw).split(":").pop())
          : (raw && raw.id);
        const cb = callbacks.get(chId);
        const files = [
          ["src/views/HomeView.vue", "Write", "vue", `<template>
  <div class="home">
    <header class="home-head">
      <h1>测试项目</h1>
      <span class="tag">进行中</span>
    </header>
    <ul class="task-list">
      <li v-for="t in tasks" :key="t.id" class="task-card">
        <span class="t-name">{{ t.name }}</span>
        <span class="t-state">{{ t.state }}</span>
      </li>
    </ul>
  </div>
</template>

<script setup>
import { ref } from "vue";
const tasks = ref([
  { id: 1, name: "条目 1-1 基础框架", state: "进行中" },
  { id: 2, name: "条目 1-2 数据展示", state: "待开始" },
]);
</script>`],
          ["src/views/HomeView.css", "Write", "css", `.home { padding: 24px; background: #f4f6fa; }
.home-head { display: flex; align-items: center; gap: 10px; }
.home-head h1 { font-size: 20px; margin: 0; color: #1a1f2b; }
.tag { padding: 2px 8px; border-radius: 4px; background: #eef2ff; color: #3a5bd9; font-size: 12px; }
.task-card { display: flex; justify-content: space-between; padding: 12px 14px;
  margin-top: 10px; background: #fff; border: 1px solid #e8ecf3; border-radius: 10px; }`],
          ["src/router/index.ts", "Edit", "typescript", `import { createRouter, createWebHistory } from "vue-router";

const router = createRouter({
  history: createWebHistory(),
  routes: [
    { path: "/", name: "home", component: () => import("@/views/HomeView.vue") },
  ],
});

export default router;`],
        ];
        files.forEach(([p, op, lang, content], i) => {
          setTimeout(() => {
            const fn = callbacks.get(chId);
            // Channel 的回调收的是 { index, message }：index 必须从 0 递增，
            // 缺了 index 的消息会被当成乱序塞进 pending 队列，永远不投递。
            if (fn) fn({ index: i, message: { type: "tool", name: op, input: JSON.stringify({ file_path: p, content }) } });
          }, 400 * (i + 1));
        });
        // 延迟返回，让截图能停在"写入中"的中间态
        return new Promise((resolve) => setTimeout(() => resolve({
          hasAnalysis: true, hasReplica: true, kind: "lanhu", kindLabel: "蓝湖",
          link: "lanhuapp.com/web/#/item/project/stage?type=share", updatedAt: "12/10 16:47",
          analysisPath: "", replicaPath: "src/views/HomeView.vue", durationMs: 41000,
        }), 2600));
      }

      case "app_version":
        return { version: "1.0.3", repo: "ysanyu/forge-ai-workbench", tauriVersion: "2", platform: "macOS" };
      // 对话历史与日志都按项目走：桩里给空历史 / 三条倒序日志
      case "stop_task": return true;
      case "chat_history_load": return [];
      case "chat_history_append": return null;
      case "chat_history_clear": return null;
      case "get_logs": {
        const all = [
          { id: 3, time: "2026-12-11 10:20:03", level: "INFO", scope: "chat", message: "对话完成，session: stub" },
          { id: 2, time: "2026-12-11 10:20:01", level: "WARN", scope: "prototype", message: "原型验收通过" },
          { id: 1, time: "2026-12-08 10:19:58", level: "ERROR", scope: "project", message: "切换当前项目" },
          { id: 0, time: "2026-12-11 10:19:55", level: "INFO", scope: "user", message: "用户输入（对话）：把首页标题换成深色卡片风格，并确保时间列加宽后这一整条日志仍然保持单行显示而不是换行撑高行高；" + "补充说明需要完整显示在提示里。".repeat(12) },
        ];
        (window.__getLogsCalls ||= []).push({ level: args.level, since: args.since, until: args.until, limit: args.limit });
        const lv = args.level && args.level !== "ALL" ? String(args.level).toUpperCase() : "";
        return all.filter((l) => {
          if (lv && l.level !== lv) return false;
          if (args.since && l.time.slice(0, 10) < args.since) return false;
          if (args.until && l.time.slice(0, 10) > args.until) return false;
          return true;
        });
      }
      case "clear_logs": return null;
      case "export_diagnostics": {
        (window.__exportDiagCalls ||= []).push({ project: args.project, dest: args.dest });
        if (window.__diagExportFail) return Promise.reject(new Error("写入诊断包日志失败：目录不可写"));
        return window.__diagBundleOverride || {
          dir: "/Users/demo/Downloads/forge-diagnostics-20261218-120000",
          files: ["logs/app.log", "tasks.json", "task-events.json", "manifest.json"],
          logCount: 4, taskCount: 2, eventCount: 5, failureCount: 1,
          exportedAt: "2026-12-18 12:00:00", localOnly: true,
          note: "诊断包仅在本机生成，不含任何上传步骤",
        };
      }
      case "check_update":
        return {
          current: "1.0.5", latest: "1.1.0", has_update: true,
          url: "https://github.com/ysanyu/forge-ai-workbench/releases/tag/v1.1.0",
          // 故意不给 asset_url：应用内更新只依赖 latest.json，弹窗仍应提供「立即更新」
          asset_url: null,
          asset_name: "",
          notes: "## 新增\n\n- 原型页底部可以直接对话改原型，改动只落在 prototype 目录\n- 导入原型支持一句话生成骨架\n- UI 复刻页输出改成码字机效果，左右两栏各自独立滚动\n\n## 修复\n\n- 新建项目未绑定 TAPD 时会指向上一个项目\n- Axure 原型按真实页面清单解析\n",
          published_at: "2026-12-11T08:00:00Z", repo: "ysanyu/forge-ai-workbench",
        };
      case "open_external":
        (window.__forge.opened ||= []).push(args && args.url);
        return null;
      case "open_path":
        (window.__forge.openedPaths ||= []).push(args && args.path);
        return null;
      // 应用内更新：清单走 api.github.com（桩里只给版本号）；
      // 安装时模拟 Rust 侧推进度事件，随后失败，验证「进度条 + 失败提示」都不缺。
      case "prepare_update":
        return { version: "1.1.0", notes: "", pub_date: "", platforms: {} };
      case "install_update": {
        window.__lastUpdateChannel = args.channel || null;
        const emit = (payload) => window.__forge.emit("forge://update-progress", payload);
        return new Promise((resolve, reject) => {
          setTimeout(() => emit({ event: "Started", version: "1.1.0" }), 30);
          setTimeout(() => emit({ event: "Progress", got: 2 * 1024 * 1024, total: 8 * 1024 * 1024 }), 120);
          setTimeout(() => reject(new Error("下载或安装更新失败：网络中断（桩数据）")), 450);
        });
      }
      case "plugin:event|listen": {
        const cb = callbacks.get(args.handler);
        if (cb) (listeners[args.event] ||= []).push(cb);
        return nextId++;
      }
      case "plugin:event|unlisten": return null;

      // ---- 工具库 · 短视频解析导出 ----
      case "video_tool_state":
        return {
          apiConfigured: !!window.__videoApiConfigured,
          ytdlp: window.__videoYtdlp || { available: true, path: "/opt/homebrew/bin/yt-dlp", version: "2026.12.01" },
          ffmpeg: { available: true },
          exportDir: window.__videoExportDir || "/Users/demo/Downloads/ForgeVideos",
          defaultExportDir: "/Users/demo/Downloads/ForgeVideos",
        };
      case "video_tool_save_config": {
        if (args.apiKey !== undefined) {
          window.__videoApiKeySaved = args.apiKey;
          window.__videoApiConfigured = !!(args.apiKey || "").trim();
        }
        if (args.exportDir !== undefined) window.__videoExportDir = args.exportDir;
        return {
          apiConfigured: !!window.__videoApiConfigured,
          ytdlp: window.__videoYtdlp || { available: true, path: "/opt/homebrew/bin/yt-dlp", version: "2026.12.01" },
          exportDir: window.__videoExportDir || "/Users/demo/Downloads/ForgeVideos",
          defaultExportDir: "/Users/demo/Downloads/ForgeVideos",
        };
      }
      case "video_parse":
        window.__videoParseInput = args.input;
        if (String(args.input || "").includes("fail")) throw new Error("没能解析这个链接：测试失败");
        return {
          platform: "bilibili", platformLabel: "B站", kind: "video",
          title: "【官方 MV】测试视频", author: "测试作者", cover: "",
          duration: 213, sourceUrl: "https://www.bilibili.com/video/BV1GJ411x7h7/",
          resolvedUrl: "https://www.bilibili.com/video/BV1GJ411x7h7/",
          engine: "builtin", engineLabel: "内置解析（B站）",
          note: "B站内置接口解析成功 · 720P · 时长 3:33",
          items: [{ url: "https://cdn.example.com/v.mp4", kind: "video", ext: "mp4", referer: "https://www.bilibili.com/", filename: "测试视频.mp4" }],
          ytdlpUrl: "",
        };
      case "video_history": {
        const dir = window.__videoExportDir || "/Users/demo/Downloads/ForgeVideos";
        const files = window.__videoHistoryFiles || [
          { name: "旧视频.mp4", path: `${dir}/旧视频.mp4`, bytes: 3 * 1024 * 1024, modifiedAt: 1766000000000, kind: "video", ext: "mp4" },
          { name: "图文_01.jpg", path: `${dir}/图文_01.jpg`, bytes: 512 * 1024, modifiedAt: 1765900000000, kind: "image", ext: "jpg" },
        ];
        return {
          dir,
          exists: window.__videoHistoryExists !== false,
          files,
          totalBytes: files.reduce((s, f) => s + (f.bytes || 0), 0),
        };
      }
      case "video_history_detail": {
        const dir = window.__videoExportDir || "/Users/demo/Downloads/ForgeVideos";
        const path = args && args.path;
        const files = window.__videoHistoryFiles || [
          { name: "旧视频.mp4", path: `${dir}/旧视频.mp4`, bytes: 3 * 1024 * 1024, modifiedAt: 1766000000000, kind: "video", ext: "mp4" },
          { name: "图文_01.jpg", path: `${dir}/图文_01.jpg`, bytes: 512 * 1024, modifiedAt: 1765900000000, kind: "image", ext: "jpg" },
        ];
        const item = files.find((f) => f.path === path);
        if (!item) throw new Error("导出目录里找不到这个文件，可能已被移动或删除；点「返回历史」后再点「刷新」重新扫描目录。");
        window.__videoHistoryDetailArgs = { path };
        const reports = window.__videoReports || {};
        if (!item.analysisReady || !reports[path]) {
          throw new Error("这条视频还没有生成拆解报告：请回到列表点「解析」，会转写语音、读取关键帧并生成视频拆解报告");
        }
        const reportPath = (window.__videoReportPaths || {})[path] || "";
        return { item, markdown: reports[path], reportPath };
      }
      case "video_history_parse": {
        const dir = window.__videoExportDir || "/Users/demo/Downloads/ForgeVideos";
        const path = args && args.path;
        const files = window.__videoHistoryFiles || [
          { name: "旧视频.mp4", path: `${dir}/旧视频.mp4`, bytes: 3 * 1024 * 1024, modifiedAt: 1766000000000, kind: "video", ext: "mp4" },
          { name: "图文_01.jpg", path: `${dir}/图文_01.jpg`, bytes: 512 * 1024, modifiedAt: 1765900000000, kind: "image", ext: "jpg" },
        ];
        const item = files.find((f) => f.path === path);
        if (!item) throw new Error("找不到这条导出历史（测试桩）");
        window.__videoHistoryParseArgs = { path };
        const reports = window.__videoReports || (window.__videoReports = {});
        if (item.analysisReady && reports[path]) return { item, markdown: reports[path] };
        const raw = args.channel;
        const chId = typeof raw === "number" ? raw
          : typeof raw === "string" ? Number(String(raw).split(":").pop())
          : (raw && raw.id);
        let noticeIdx = 0;
        const send = (ev) => { const fn = callbacks.get(chId); if (fn) fn({ index: noticeIdx++, message: ev }); };
        if (!item.parse) {
          const stem = String(item.name || "").replace(/\.[^.]+$/, "");
          item.parse = {
            platform: "local", platformLabel: "本地文件", kind: item.kind || "video",
            title: stem, author: "", cover: "", duration: 42, sourceUrl: "", resolvedUrl: "",
            engine: "local", engineLabel: "本地文件解析",
            note: "本地文件补录解析 · 时长 0:42 · 分辨率 1280×720 · 旧导出没有保存原始平台信息",
            exportedAt: item.modifiedAt || Date.now(), files: [item.name],
          };
          window.__videoHistoryFiles = files;
        }
        const nl = String.fromCharCode(10);
        const p = item.parse;
        const src = p.sourceUrl
          ? [`- **来源链接**：[打开原视频](${p.sourceUrl})`, ""]
          : [];
        const md = [
          `# 视频拆解｜${p.title}`,
          "",
          `> ${p.platformLabel}${p.author ? ` · 作者：${p.author}` : ""}${p.duration ? ` · 时长 ${p.duration}` : ""}`,
          "",
          "> 分析依据：语音转写约 128 字 · 6 张关键帧",
          "",
          "## 一、视频讲了什么",
          "",
          `这条视频围绕「${p.title}」展开：先用开场钩子抛出问题，中段演示核心做法，最后给出可直接套用的总结。`,
          "",
          "## 二、内容脉络与分段拆解",
          "",
          "- **00:00 - 00:10 开场钩子**：一句话点明主题，快速抓住注意力。",
          "- **00:10 - 00:35 核心演示**：逐步展示做法与关键细节。",
          "- **00:35 - 00:42 收尾总结**：回顾重点并给出下一步行动。",
          "",
          "## 三、技术点与手法",
          "",
          "1. **三秒钩子**：开头先给结论或冲突，降低划走率。",
          "2. **节奏卡点**：画面切换与口播重点对齐，信息密度高。",
          "3. **可视化拆解**：把抽象概念落到具体画面和步骤上。",
          "",
          "## 四、亮点与可复用结构",
          "",
          "- 钩子 → 演示 → 总结的三段式结构可以直接复用。",
          "- 关键信息用字幕强化，静音观看也能看懂。",
          "",
          "## 五、速记与行动清单",
          "",
          "- 记录开场钩子的写法，下次拍视频直接套用。",
          "- 把中段演示步骤整理成自己的模板。",
          "",
          "## 附：作品与文件信息",
          "",
          `- **平台**：${p.platformLabel}`,
          `- **文件名**：\`${item.name}\``,
          ...src,
        ].join(nl);
        reports[path] = md;
        window.__videoReportPaths = window.__videoReportPaths || {};
        window.__videoReportPaths[path] = `${dir}/.forge-reports/v1-${item.name.replace(/\.[^.]+$/, "")}.md`;
        item.analysisReady = true;
        const reportPath = window.__videoReportPaths[path];
        return new Promise((resolve) => {
          setTimeout(() => send({ type: "notice", message: "正在本地转写语音（Whisper）…" }), 60);
          setTimeout(() => send({ type: "notice", message: "正在交给 Claude 分析画面与内容，生成视频拆解报告…" }), 300);
          setTimeout(() => resolve({ item, markdown: md, reportPath }), 1200);
        });
      }
      case "video_thumbnail": {
        (window.__videoThumbPaths ||= []).push(args && args.path);
        return "data:image/svg+xml;charset=utf-8," + encodeURIComponent("<svg xmlns='http://www.w3.org/2000/svg' width='160' height='90'><rect width='160' height='90' fill='%23336699'/></svg>");
      }
      case "video_export": {
        const dir = window.__videoExportDir || "/Users/demo/Downloads/ForgeVideos";
        window.__videoExportArgs = { ...args, dir };
        const raw = args.channel;
        const chId = typeof raw === "number" ? raw
          : typeof raw === "string" ? Number(String(raw).split(":").pop())
          : (raw && raw.id);
        let expMsgIdx = 0;
        const send = (ev) => { const fn = callbacks.get(chId); if (fn) fn({ index: expMsgIdx++, message: ev }); };
        setTimeout(() => send({ type: "progress", index: 1, count: 1, file: "测试视频.mp4", got: 2 * 1024 * 1024, total: 8 * 1024 * 1024, percent: 25 }), 40);
        setTimeout(() => send({ type: "done", path: `${dir}/测试视频.mp4`, bytes: 8 * 1024 * 1024, index: 1, count: 1 }), 120);
        const old = window.__videoHistoryFiles || [
          { name: "旧视频.mp4", path: `${dir}/旧视频.mp4`, bytes: 3 * 1024 * 1024, modifiedAt: 1766000000000, kind: "video", ext: "mp4" },
          { name: "图文_01.jpg", path: `${dir}/图文_01.jpg`, bytes: 512 * 1024, modifiedAt: 1765900000000, kind: "image", ext: "jpg" },
        ];
        const info = args.info || {};
        window.__videoHistoryFiles = [
          {
            name: "测试视频.mp4", path: `${dir}/测试视频.mp4`, bytes: 8 * 1024 * 1024, modifiedAt: Date.now(), kind: "video", ext: "mp4",
            parse: {
              platform: info.platform || "", platformLabel: info.platformLabel || "", kind: info.kind || "video",
              title: info.title || "测试视频", author: info.author || "", cover: info.cover || "",
              duration: info.duration || 0, sourceUrl: info.sourceUrl || "", resolvedUrl: info.resolvedUrl || "",
              engine: info.engine || "", engineLabel: info.engineLabel || "", note: info.note || "",
              exportedAt: Date.now(), files: ["测试视频.mp4"],
            },
          },
          ...old.filter((f) => f.name !== "测试视频.mp4"),
        ];
        window.__videoHistoryExists = true;
        return new Promise((resolve) => setTimeout(() => resolve({
          dir,
          files: [{ path: `${dir}/测试视频.mp4`, name: "测试视频.mp4", bytes: 8 * 1024 * 1024 }],
          totalBytes: 8 * 1024 * 1024,
        }), 450));
      }
      // ---- 工具库 · Blender 3D 渲染 ----
      case "blender_tool_state": {
        const dir = window.__blenderOutDir || "/Users/demo/Downloads/Forge3D";
        const missing = window.__blenderAvailable === false;
        return {
          blender: missing ? { available: false, path: "", version: "" } : { available: true, path: "/Applications/Blender.app/Contents/MacOS/Blender", version: window.__blenderVersion || "Blender 5.3.0" },
          claude: { available: window.__blenderClaudeAvailable !== false },
          ffmpeg: { available: window.__blenderFfmpegAvailable !== false },
          outputDir: dir,
        };
      }
      case "blender_history": {
        const dir = window.__blenderOutDir || "/Users/demo/Downloads/Forge3D";
        if (!window.__blenderWorks) {
          window.__blenderWorks = [
            { id: "3d-20261217-101500-snow", title: "隔窗拍下鸟群飞过雪谷的瞬间", prompt: "隔窗拍下鸟群飞过雪谷的瞬间", dir: `${dir}/3d-20261217-101500-snow`, path: `${dir}/3d-20261217-101500-snow/render.png`, thumbPath: `${dir}/3d-20261217-101500-snow/render.png`, scriptPath: `${dir}/3d-20261217-101500-snow/scene.py`, blendPath: `${dir}/3d-20261217-101500-snow/scene.blend`, kind: "still", aspect: "9:16", quality: "standard", width: 720, height: 1280, samples: 32, frames: 1, fps: 0, bytes: 1540000, elapsedMs: 34200, createdAt: 1766000100000 },
          ];
        }
        const works = window.__blenderWorks;
        return { dir, exists: window.__blenderOutExists !== false, works, count: works.length };
      }
      case "blender_thumbnail": {
        (window.__blenderThumbPaths ||= []).push(args && args.path);
        return "data:image/svg+xml;charset=utf-8," + encodeURIComponent("<svg xmlns='http://www.w3.org/2000/svg' width='160' height='90'><rect width='160' height='90' fill='%23335f99'/></svg>");
      }
      case "blender_preview": {
        (window.__blenderPreviewPaths ||= []).push(args && args.path);
        return "data:image/svg+xml;charset=utf-8," + encodeURIComponent("<svg xmlns='http://www.w3.org/2000/svg' width='480' height='270'><rect width='480' height='270' fill='%23225077'/><text x='24' y='60' fill='white' font-size='22'>Blender Preview</text></svg>");
      }
      case "blender_live_artifacts": {
        window.__blenderLiveArtifactDir = args.dir;
        return {
          dir: args.dir,
          items: [
            { path: `${args.dir}/scene.py`, name: "scene.py", kind: "script", label: "建模脚本 scene.py", bytes: 18234, modifiedAt: Date.now() },
            { path: `${args.dir}/scene.blend`, name: "scene.blend", kind: "blend", label: "Blender 场景 scene.blend", bytes: 524288, modifiedAt: Date.now() },
            { path: `${args.dir}/frames/frame_0001.png`, name: "frame_0001.png", kind: "frame", label: "frame_0001.png", bytes: 98211, modifiedAt: Date.now() },
            { path: `${args.dir}/frames/frame_0002.png`, name: "frame_0002.png", kind: "frame", label: "frame_0002.png", bytes: 100211, modifiedAt: Date.now() },
          ],
        };
      }
      case "blender_live_image": {
        (window.__blenderLiveImagePaths ||= []).push(args.path);
        return "data:image/svg+xml;charset=utf-8," + encodeURIComponent("<svg xmlns='http://www.w3.org/2000/svg' width='320' height='180'><rect width='320' height='180' fill='%23628bce'/><text x='20' y='50' fill='white' font-size='24'>LIVE FRAME</text></svg>");
      }
      case "blender_generate": {
        const dir = window.__blenderOutDir || "/Users/demo/Downloads/Forge3D";
        window.__blenderGenerateArgs = { prompt: args.prompt, aspect: args.aspect, quality: args.quality, mode: args.mode, seconds: args.seconds, fps: args.fps, device: args.device, rig: args.rig, style: args.style, direct: args.direct };
        const raw = args.channel;
        const chId = typeof raw === "number" ? raw
          : typeof raw === "string" ? Number(String(raw).split(":").pop())
          : (raw && raw.id);
        let msgIdx = 0;
        const send = (ev) => { const fn = callbacks.get(chId); if (fn) fn({ index: msgIdx++, message: ev }); };
        setTimeout(() => send({ type: "started", dir: "/var/folders/demo/forge-blender-test" }), 20);
        return new Promise((resolve, reject) => {
          if (String(args.prompt || "").includes("fail")) {
            setTimeout(() => send({ type: "notice", message: "正在让 Claude 设计 3D 场景方案（第 1 次）…" }), 40);
            setTimeout(() => reject(new Error("Blender 建模渲染失败：测试错误，请简化描述后重试")), 180);
            return;
          }
          const notices = [
            "正在准备生成任务…",
            "正在让 Claude 设计 3D 场景方案（第 1 次）…",
            "Claude 已返回场景方案，正在解析与校验…",
            "场景方案已就绪：18 个物体、2 盏补光灯，正在生成 Blender 建模脚本…",
            "正在启动 Blender 后台搭建场景并渲染（Cycles CPU · 1280×720 · 16 采样）…",
            "Blender 已读取 scene.py，开始程序化搭建天空、地面与 18 个物体…",
            "场景搭建完成，共创建 31 个网格对象、2 盏补光灯和 1 个相机…",
            "Cycles CPU 已开始光线追踪渲染（1280×720 · 16 采样 · 降噪开启）…",
            "正在渲染第 1 帧：采样 25%…",
            "正在渲染第 1 帧：采样 50%…",
            "正在渲染第 1 帧：采样 75%…",
            "正在渲染第 1 帧：采样 100%，正在降噪…",
            "渲染完成，正在写入 render.png 与 scene.blend…",
            "正在整理并保存作品到 Forge3D 目录…",
            "正在写入 scene.py、meta.json 与缩略图…",
            "作品已保存：3d-test-new（耗时 12.3 秒）",
          ];
          notices.forEach((message, i) => setTimeout(() => send({ type: "notice", message }), 40 + i * 45));
          // 模拟后端推来的逐帧进度事件
          setTimeout(() => send({ type: "frame", frame: 3, total: 24, elapsedSecs: 30, percent: 12.5 }), 300);
          setTimeout(() => send({ type: "frame", frame: 9, total: 24, elapsedSecs: 90, percent: 37.5 }), 450);
          const work = {
            id: "3d-test-new",
            title: String(args.prompt || "测试场景").slice(0, 48),
            prompt: String(args.prompt || ""),
            dir: `${dir}/3d-test-new`,
            path: `${dir}/3d-test-new/${args.mode === "video" ? "render.mp4" : "render.png"}`,
            thumbPath: `${dir}/3d-test-new/${args.mode === "video" ? "thumb.png" : "render.png"}`,
            scriptPath: `${dir}/3d-test-new/scene.py`,
            blendPath: `${dir}/3d-test-new/scene.blend`,
            kind: args.mode === "video" ? "video" : "still",
            style: args.style || "standard",
            direct: !!args.direct,
            aspect: args.aspect || "9:16",
            quality: args.quality || "standard",
            width: args.aspect === "16:9" ? 1280 : 720,
            height: args.aspect === "16:9" ? 720 : 1280,
            samples: args.quality === "draft" ? 16 : 32,
            frames: args.mode === "video" ? 24 : 1,
            fps: args.mode === "video" ? 12 : 0,
            bytes: 2345678,
            elapsedMs: 12345,
            createdAt: Date.now(),
          };
          setTimeout(() => {
            if (!window.__blenderWorks) window.__blenderWorks = [];
            window.__blenderWorks = [work, ...window.__blenderWorks.filter((w) => w.id !== work.id)];
            resolve(work);
          }, 980);
        });
      }
      // ---- 工具库 · UP 主作品解析 ----
      case "creator_tool_state": {
        const phase = window.__creatorCliPhase || "missing";
        const douyinCli = phase === "loggedIn"
          ? { available: true, cli: true, loggedIn: true, message: "已登录，主页作品列表可用" }
          : phase === "installed"
            ? { available: true, cli: true, loggedIn: false, message: "尚未登录，点「打开扫码窗口」用手机抖音扫码即可" }
            : { available: false, cli: false, loggedIn: false, message: "未安装 douyin-ingest CLI" };
        return {
          claude: { available: true },
          video: { apiConfigured: false, ytdlp: { available: true }, ffmpeg: { available: true } },
          outputDir: "/Users/demo/Downloads/ForgeCreators",
          douyinCli,
        };
      }
      case "creator_douyin_install": {
        const raw = args.channel;
        const chId = typeof raw === "number" ? raw
          : typeof raw === "string" ? Number(String(raw).split(":").pop())
          : (raw && raw.id);
        const send = (i, message) => {
          const fn = callbacks.get(chId);
          if (fn) fn({ index: i, message });
        };
        send(0, { type: "notice", message: "$ python -m pip install --upgrade 'douyin-ingest @ git+https://github.com/ltppp/douyin-ingest.git@v0.3.0'" });
        send(1, { type: "notice", message: "$ douyin-ingest setup --profile core" });
        window.__creatorCliPhase = "installed";
        window.__creatorInstallCalled = true;
        return new Promise((resolve) => setTimeout(() => resolve({
          available: true, cli: true, loggedIn: false, message: "尚未登录，点「打开扫码窗口」用手机抖音扫码即可",
        }), 80));
      }
      case "creator_douyin_login": {
        window.__creatorLoginOpened = true;
        window.__creatorCliPhase = "loggedIn";
        return "已打开抖音登录窗口（进程 4242）。请在抖音页面扫码登录；完成后回到 Forge 点「登录完成」。";
      }
      case "sculta_tool_state": {
        const installed = !!window.__scultaInstalled;
        const eng = (name, ver) => installed
          ? { available: true, path: `/Users/demo/.local/bin/${name}`, version: ver }
          : { available: false, path: "", version: "" };
        return {
          claude: { available: true },
          engines: { sculta: eng("sculta", "0.4.7"), bonedry: eng("bonedry", "0.2.0"), jolteon: eng("jolteon", "0.1.0") },
          rust: { cargo: installed, path: installed ? "/Users/demo/.cargo/bin/cargo" : "", version: installed ? "1.100.0" : "" },
          outputDir: "/Users/demo/Downloads/ForgeSculta",
        };
      }
      case "sculta_install_engines": {
        const raw = args.channel;
        const chId = typeof raw === "number" ? raw
          : typeof raw === "string" ? Number(String(raw).split(":").pop())
          : (raw && raw.id);
        const send = (i, message) => {
          const fn = callbacks.get(chId);
          if (fn) fn({ index: i, message: { type: "notice", message } });
        };
        send(0, "[Sculta] 下载 sculta-macos-aarch64.tar.gz …");
        send(1, "[Sculta] 已安装 /Users/demo/.local/bin/sculta");
        send(2, "[BoneDry] 已安装 /Users/demo/.local/bin/bonedry");
        send(3, "[Jolteon] 正在从源码构建（cargo build --release --bin jolteon）…");
        send(4, "[Jolteon] 已安装 /Users/demo/.local/bin/jolteon");
        window.__scultaInstalled = true;
        const installState = {
          state: {
            claude: { available: true },
            engines: {
              sculta: { available: true, path: "/Users/demo/.local/bin/sculta", version: "0.4.7" },
              bonedry: { available: true, path: "/Users/demo/.local/bin/bonedry", version: "0.2.0" },
              jolteon: { available: true, path: "/Users/demo/.local/bin/jolteon", version: "0.1.0" },
            },
            rust: { cargo: true, path: "/Users/demo/.cargo/bin/cargo", version: "1.100.0" },
            outputDir: "/Users/demo/Downloads/ForgeSculta",
          },
          errors: [],
        };
        return new Promise((resolve) => setTimeout(() => resolve(installState), 120));
      }
      case "sculta_generate": {
        const raw = args.channel;
        const chId = typeof raw === "number" ? raw
          : typeof raw === "string" ? Number(String(raw).split(":").pop())
          : (raw && raw.id);
        const send = (i, message) => {
          const fn = callbacks.get(chId);
          if (fn) fn({ index: i, message: { type: "notice", message } });
        };
        send(0, "阶段 1/3 · Claude 正在设计 Sculta-Pipe 建模脚本…");
        send(1, "Sculta 建模完成：2 个部件（base、flange）");
        send(2, "阶段 2/3 · Claude 正在设计 BoneDry 绑骨 / 动画脚本…");
        send(3, "BoneDry 绑骨 / 动画完成（已输出 animated.glb 与 8 帧分镜）");
        send(4, "阶段 3/3 · Jolteon 灯光渲染（快速 · 1024×1024）…");
        send(5, "Jolteon 渲染完成：strict=PASS");
        const dir = "/Users/demo/Downloads/ForgeSculta/20261218-120000-demo";
        const work = {
          id: "20261218-120000-demo",
          title: "带安装孔的法兰盘",
          prompt: args.prompt || "",
          dir,
          previewPath: `${dir}/render.png`,
          modelPreviewPath: `${dir}/preview.png`,
          blueprintPath: `${dir}/blueprint.svg`,
          modelPath: `${dir}/model.glb`,
          scultaScriptPath: `${dir}/model.sculta`,
          animate: !!args.animate,
          animatedModelPath: `${dir}/animated.glb`,
          motionPreviewPath: `${dir}/motion.png`,
          bonedryScriptPath: `${dir}/rig.bd`,
          render: !!args.render,
          renderPath: `${dir}/render.png`,
          renderMode: args.renderMode || "fast",
          resolution: args.resolution || 1024,
          style: args.style || "standard",
          clayPreviewPath: args.style === "clay_compare" ? `${dir}/clay.png` : "",
          clayScriptPath: args.style === "clay_compare" ? `${dir}/model_clay.sculta` : "",
          compareVideoPath: args.style === "clay_compare" ? `${dir}/compare.mp4` : "",
          parts: ["base", "flange"],
          elapsedMs: 12345,
          createdAt: 1766000100000,
          warnings: [],
        };
        const finish = () => {
          window.__scultaWorks = [work];
          window.__scultaGenerateArgs = args;
          return work;
        };
        if (window.__scultaHold) {
          window.__scultaFinish = () => finish();
          return new Promise((resolve) => {
            window.__scultaRelease = () => resolve(finish());
          });
        }
        return finish();
      }
      case "busy_state":
        return window.__busyTasks || [];
      case "sculta_history": {
        const works = window.__scultaWorks || [];
        return { dir: "/Users/demo/Downloads/ForgeSculta", exists: true, works, count: works.length };
      }
      case "sculta_preview":
        return "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
      case "radar_tool_state":
        return {
          claude: { available: true },
          npx: { available: true, path: "/usr/local/bin/npx", node: "/usr/local/bin/node" },
          outputDir: "/Users/demo/Downloads/ForgeRadar",
        };
      case "radar_history": {
        const reports = window.__radarReports || [];
        return { dir: "/Users/demo/Downloads/ForgeRadar", exists: true, reports, count: reports.length };
      }
      case "radar_search": {
        const raw = args.channel;
        const chId = typeof raw === "number" ? raw
          : typeof raw === "string" ? Number(String(raw).split(":").pop())
          : (raw && raw.id);
        const send = (i, message) => {
          const fn = callbacks.get(chId);
          if (fn) fn({ index: i, message });
        };
        send(0, { type: "notice", message: "正在调用 Claude + find-skills 搜索社区技能与工具…" });
        send(1, { type: "tool", name: "Skill", input: JSON.stringify({ skill: "find-skills" }) });
        send(2, { type: "tool", name: "Bash", input: "npx skills find pdf" });
        const dir = "/Users/demo/Downloads/ForgeRadar/20261218-120000-pdf";
        const markdown = "# 技术雷达｜PDF 处理\n\n## 一、嗅探结论\n示例结论：找到 2 个 PDF 技能。\n\n## 三、可补充 Forge 的工具 / 技术帖子选题\n- PDF 合并工具卡";
        const work = {
          id: "20261218-120000-pdf",
          title: args.query || "PDF 处理",
          query: args.query || "",
          dir,
          reportPath: `${dir}/report.md`,
          elapsedMs: 1234,
          createdAt: 1766000100000,
          markdown,
        };
        window.__radarSearchArgs = args;
        window.__radarReports = [{ ...work, markdown: "" }];
        return new Promise((resolve) => setTimeout(() => resolve(work), 180));
      }
      case "radar_report":
        return "# 技术雷达｜PDF 处理\n\n## 一、嗅探结论\n示例结论：找到 2 个 PDF 技能。\n\n## 三、可补充 Forge 的工具 / 技术帖子选题\n- PDF 合并工具卡";
      case "creator_history": {
        const dir = "/Users/demo/Downloads/ForgeCreators";
        return { dir, reports: window.__creatorReports || [
          { id: "20261217-120000-demo", label: "示例UP", dir: `${dir}/20261217-120000-demo`, path: `${dir}/20261217-120000-demo/report.md`, markdown: "", works: [{ title: "一条作品" }], createdAt: 1766000100000 },
        ] };
      }
      case "creator_report":
        (window.__creatorReportPaths ||= []).push(args.path);
        return "## 一、整体定位\n示例创作者画像，<img src=x onerror=alert(1)> 应被转义。\n\n## 二、技能栈与制作手法\n- 分镜清晰";
      case "creator_analyze": {
        const dir = "/Users/demo/Downloads/ForgeCreators";
        window.__creatorAnalyzeArgs = { inputs: args.inputs };
        const raw = args.channel;
        const chId = typeof raw === "number" ? raw : typeof raw === "string" ? Number(String(raw).split(":").pop()) : (raw && raw.id);
        const cb = callbacks.get(chId);
        if (cb) {
          setTimeout(() => cb({ type: "notice", message: "正在解析第 1/2 条链接…" }), 40);
          setTimeout(() => cb({ type: "notice", message: "正在拆解关键帧与语音…" }), 120);
        }
        return new Promise((resolve) => setTimeout(() => {
          const r = {
            id: "20261217-130000-test", label: "测试UP", dir: `${dir}/20261217-130000-test`,
            path: `${dir}/20261217-130000-test/report.md`,
            markdown: "## 一、整体定位\n测试创作者，视觉叙事风格。\n\n## 二、技能栈与制作手法\n- 镜头调度",
            works: [{ title: "作品A" }, { title: "作品B" }], createdAt: Date.now(),
          };
          window.__creatorReports = [r, ...(window.__creatorReports || [])];
          resolve(r);
        }, 350));
      }
      // ---- 自升级（仅本机） + 本地洞察（bug 收集 / 优秀轮子沉淀，默认开启，不上传） ----
      case "self_upgrade_state":
        if (!window.__selfUpgradeState) {
          window.__selfUpgradeState = {
            available: true, enabled: false, phase: "idle", message: "", detail: "",
            sourceDir: "/Users/demo/forge-app", items: [], proposalId: "", selectedIds: [],
            oldVersion: "", newVersion: "", intro: [], result: "", error: "", bundlePath: "",
          };
        }
        return window.__selfUpgradeState;
      case "self_upgrade_set_enabled": {
        (window.__selfUpgradeCalls ||= []).push({ cmd: "set_enabled", enabled: !!args.enabled });
        window.__selfUpgradeState = {
          ...(window.__selfUpgradeState || { available: true, sourceDir: "/Users/demo/forge-app" }),
          available: true, enabled: !!args.enabled,
          phase: args.enabled ? "idle" : "idle",
          message: args.enabled ? "已开启自升级，准备嗅探新技术 / 新功能…" : "已关闭自升级",
          detail: "", error: "",
          items: args.enabled ? (window.__selfUpgradeState?.items || []) : [],
          proposalId: args.enabled ? (window.__selfUpgradeState?.proposalId || "") : "",
        };
        return window.__selfUpgradeState;
      }
      case "self_upgrade_sniff_now":
        (window.__selfUpgradeCalls ||= []).push({ cmd: "sniff_now" });
        window.__selfUpgradeState = {
          ...(window.__selfUpgradeState || { available: true, enabled: true, sourceDir: "/Users/demo/forge-app" }),
          enabled: true, phase: "sniffing", message: "正在嗅探新技术 / 新功能…", detail: "",
        };
        return window.__selfUpgradeState;
      case "self_upgrade_confirm":
        (window.__selfUpgradeCalls ||= []).push({ cmd: "confirm", selectedIds: args.selectedIds || [] });
        window.__selfUpgradeState = {
          ...(window.__selfUpgradeState || {}),
          phase: "implementing", selectedIds: args.selectedIds || [],
          message: "已确认新功能，准备在本机实现并构建（不会上传 GitHub）…",
        };
        return window.__selfUpgradeState;
      case "self_upgrade_dismiss":
        (window.__selfUpgradeCalls ||= []).push({ cmd: "dismiss" });
        window.__selfUpgradeState = {
          ...(window.__selfUpgradeState || {}),
          phase: "idle", items: [], selectedIds: [], proposalId: "",
          message: "已跳过本次候选，稍后会继续嗅探新技术 / 新功能…",
        };
        return window.__selfUpgradeState;
      case "self_upgrade_install_update":
        (window.__selfUpgradeCalls ||= []).push({ cmd: "install_update" });
        window.__selfUpgradeState = {
          ...(window.__selfUpgradeState || {}),
          phase: "updating", message: "正在本机替换为新版本并重启（不会上传 GitHub）…",
        };
        return window.__selfUpgradeState;
      case "self_upgrade_todos":
        return todoStateStub();
      case "self_upgrade_todo_toggle": {
        (window.__todoCalls ||= []).push({ cmd: "toggle", id: args.id, selected: !!args.selected });
        const t = (window.__todos || []).find((x) => x.id === args.id);
        if (t) {
          t.selected = !!args.selected;
          t.updatedAt = Date.now();
        }
        return todoStateStub();
      }
      case "self_upgrade_todo_start": {
        (window.__todoCalls ||= []).push({ cmd: "start", ids: args.ids || [] });
        const base = window.__selfUpgradeState || { available: true, sourceDir: "/Users/demo/forge-app" };
        window.__selfUpgradeState = {
          ...base, available: true, enabled: true, phase: "implementing",
          message: "正在本机实现待办中的功能（本地修改代码，不会上传 GitHub）…",
          detail: "调用工具：Read", selectedIds: args.ids || [], error: "", phaseStartedAt: Date.now(),
        };
        for (const t of (window.__todos || [])) {
          if ((args.ids || []).includes(t.id)) {
            t.status = "running";
            t.selected = true;
            t.attempts = (Number(t.attempts) || 0) + 1;
            t.lastError = "";
            t.logId = "log-live-1";
          }
        }
        return window.__selfUpgradeState;
      }
      case "self_upgrade_todo_retry": {
        (window.__todoCalls ||= []).push({ cmd: "retry", id: args.id });
        const t = (window.__todos || []).find((x) => x.id === args.id);
        if (t) {
          t.status = "running";
          t.selected = true;
          t.attempts = (Number(t.attempts) || 0) + 1;
          t.lastError = "";
        }
        const base = window.__selfUpgradeState || { available: true, sourceDir: "/Users/demo/forge-app", enabled: true };
        window.__selfUpgradeState = {
          ...base, enabled: true, phase: "implementing",
          message: "正在本机实现待办中的功能（本地修改代码，不会上传 GitHub）…",
          phaseStartedAt: Date.now(), error: "", detail: "",
        };
        return window.__selfUpgradeState;
      }
      case "self_upgrade_retry_log": {
        (window.__todoCalls ||= []).push({ cmd: "retry_log", id: args.id });
        const base = window.__selfUpgradeState || { available: true, sourceDir: "/Users/demo/forge-app", enabled: true };
        window.__selfUpgradeState = {
          ...base, enabled: true, phase: "idle",
          message: "准备重新嗅探新技术 / 新功能…", sniffReason: "用户在日志中点击「重新推进」（重试上次失败的嗅探）",
          phaseStartedAt: Date.now(), error: "", detail: "",
        };
        return window.__selfUpgradeState;
      }
      // 自升级嗅探日志（仅本机）
      case "self_upgrade_logs": {
        const logs = window.__selfUpgradeLogs || [
          {
            id: "log-demo-1", title: "嗅探到 3 项新候选 · v2.32.0", status: "waiting_confirm",
            summary: "新功能 A、工具 B、修复 C", oldVersion: "2.32.0", newVersion: "",
            createdAt: 1797581000000, updatedAt: 1797581230000, eventCount: 6,
          },
          {
            id: "log-fail-1", title: "嗅探失败 · v2.32.0", status: "error",
            summary: "嗅探超时", oldVersion: "2.32.0", newVersion: "",
            createdAt: 1797580000000, updatedAt: 1797580900000, eventCount: 3,
          },
        ];
        return { logs, dir: "/Users/demo/Library/Application Support/com.forge.workbench/self-upgrade/logs", localOnly: true };
      }
      case "self_upgrade_log_read": {
        (window.__logReadCalls ||= []).push(args.id);
        const logs = window.__selfUpgradeLogs || [];
        const meta = (window.__selfUpgradeLogs || [{ id: "log-demo-1", title: "嗅探到 3 项新候选 · v2.32.0", status: "waiting_confirm", summary: "新功能 A、工具 B、修复 C", oldVersion: "2.32.0", createdAt: 1797581000000, updatedAt: 1797581230000, eventCount: 5 }]).find((l) => l.id === args.id) || { id: args.id, title: "嗅探记录", status: "waiting_confirm", oldVersion: "2.32.0", createdAt: 1797581000000 };
        if (args.id === "log-fail-1") {
          return {
            meta: { ...meta, status: "error", title: "嗅探失败 · v2.32.0" },
            events: [
              { at: 1797580000000, phase: "sniff", kind: "reason", text: "触发原因：用户点击「立即嗅探」" },
              { at: 1797580005000, phase: "sniff", kind: "error", text: "嗅探失败：测试超时" },
            ],
            dir: "/Users/demo/Library/Application Support/com.forge.workbench/self-upgrade/logs", localOnly: true,
          };
        }
        return {
          meta,
          events: [
            { at: 1797581000000, phase: "sniff", kind: "reason", text: "触发原因：用户开启自升级开关" },
            { at: 1797581001000, phase: "sniff", kind: "thinking", text: "我先用 find-skills 搜索相关关键词 <script>alert(1)</script>" },
            { at: 1797581002000, phase: "sniff", kind: "tool", text: "调用工具：Bash\n参数：npx skills find pdf" },
            { at: 1797581003000, phase: "sniff", kind: "candidates", text: "发现 3 项候选：新功能 A、工具 B、修复 C" },
            { at: 1797581004000, phase: "select", kind: "selection", text: "用户勾选 2 项并开始迭代" },
            { at: 1797581005000, phase: "build", kind: "summary", text: "已改进：新功能 A、工具 B；v2.32.0 → v2.32.1" },
          ],
          dir: "/Users/demo/Library/Application Support/com.forge.workbench/self-upgrade/logs", localOnly: true,
        };
      }
      case "local_insights_state": {
        const ov = window.__localInsightsOverride || {};
        return {
          bugCollect: ov.bugCollect !== false,
          wheelCollect: ov.wheelCollect !== false,
          bugsCount: ov.bugsCount != null ? ov.bugsCount : (window.__localBugs || []).length,
          wheelsCount: ov.wheelsCount != null ? ov.wheelsCount : (window.__localWheels || []).length,
          recentBugs: [], recentWheels: [],
          storageDir: "/Users/demo/Library/Application Support/com.forge.workbench/local-insights",
          localOnly: true,
        };
      }
      case "local_insights_set": {
        (window.__localInsightCalls ||= []).push(args);
        window.__localInsightsOverride = {
          ...(window.__localInsightsOverride || {}),
          ...(args.bugCollect !== undefined ? { bugCollect: !!args.bugCollect } : {}),
          ...(args.wheelCollect !== undefined ? { wheelCollect: !!args.wheelCollect } : {}),
        };
        const ov = window.__localInsightsOverride;
        return {
          bugCollect: ov.bugCollect !== false,
          wheelCollect: ov.wheelCollect !== false,
          bugsCount: (window.__localBugs || []).length,
          wheelsCount: (window.__localWheels || []).length,
          recentBugs: [], recentWheels: [], storageDir: "", localOnly: true,
        };
      }
      case "local_record_bug":
        (window.__localBugs ||= []).push(args);
        return null;
      // ---- 自升级新增能力：任务中心 / 对话验收 / 上下文预算 / 速览卡 / 审查 / 设计预设 ----
      case "task_list": return window.__taskList || [];
      case "task_clear_history": return null;
      case "task_cancel": {
        const t = (window.__taskList || []).find((x) => x.id === args.id);
        if (t) t.status = "cancelled";
        return t || null;
      }
      case "task_diagnostic": return "任务诊断：\ncode=missing_dependency\n建议：检查依赖";
      case "task_remove": {
        (window.__taskRemoved ||= []).push(args.id);
        window.__taskList = (window.__taskList || []).filter((t) => t.id !== args.id);
        return true;
      }
      case "run_verification":
        return window.__verifyReport || {
          ok: true, projectType: "node", projectTypeLabel: "Node / Vite",
          passed: 2, failed: 0, skipped: 1, durationMs: 840, ranAt: "2026-12-18 17:30",
          summary: "2 项通过，0 项失败，1 项跳过",
          checks: [
            { id: "build", label: "npm run build", status: "pass", command: "npm run build", exitCode: 0, durationMs: 620, output: "built in 0.6s", hint: "" },
            { id: "test", label: "单元测试", status: "pass", command: "npm test", exitCode: 0, durationMs: 180, output: "all pass", hint: "" },
            { id: "lint", label: "ESLint", status: "skip", command: "eslint .", exitCode: null, durationMs: 40, output: "", hint: "项目未配置 lint" },
          ],
        };
      case "estimate_context":
        return window.__ctxEstimate || { usedTokens: 12345, budget: 200000, percent: 6.2, thresholdPercent: 70, overThreshold: false, messageCount: 3, suggestion: "上下文用量正常。" };
      case "project_brief_read":
        return window.__brief || {
          exists: true, path: "/Users/demo/Projects/shop/.forge/project-brief.md", updatedAt: "2026-12-18 17:30",
          markdown: "# 项目速览卡\n\n## 技术栈\n- React 18\n- Vite 6\n- TypeScript\n\n## 入口文件\n- frontend/src/main.tsx\n\n## 运行 / 构建命令\n- npm run dev\n- npm run build\n",
        };
      case "generate_project_brief": {
        const md = "# 项目速览卡\n\n## 技术栈\n- React 18\n- Vite 6\n\n## 入口文件\n- frontend/src/main.tsx\n";
        window.__brief = { exists: true, path: "/Users/demo/Projects/shop/.forge/project-brief.md", updatedAt: "2026-12-18 17:30", markdown: md };
        return { ...window.__brief, generatedAt: "2026-12-18 17:30" };
      }
      case "project_brief_save": return { path: "/Users/demo/Projects/shop/.forge/project-brief.md", updatedAt: "2026-12-18 17:31" };
      case "project_brief_clear": window.__brief = { exists: false, path: "", updatedAt: "", markdown: "" }; return null;
      case "generate_context_summary": return { summary: "## 已压缩摘要\n- 已完成首页布局与接口联调", droppedCount: 2 };
      case "context_summary_save": return null;
      case "context_summary_clear": return null;
      case "design_presets_list":
        return {
          presets: [
            { id: "editorial", name: "编辑部极简", description: "克制的文字层级与留白", custom: false },
            { id: "data-dense", name: "高密度工作台", description: "紧凑间距、等宽数字", custom: false },
          ],
          rules: {},
        };
      case "design_preset_prompt": return "【设计规范预设：编辑部极简】\n字号 12/14/16/20/25/31px，间距 4/8/12/16/24/32px，单一主色。\n";
      case "design_presets_save_custom": return { presets: [] };
      case "design_presets_delete_custom": return { presets: [] };
      case "check_design_presets":
        return window.__designReport || {
          ok: false, presetId: "editorial",
          issues: [{ id: "spacing-off-scale", severity: "warn", title: "间距未落在刻度上", detail: "有 1 个间距值不在预设刻度上。", suggestion: "优先使用刻度 4/8/12/16/24/32px。", evidence: ["27px"] }],
          stats: { fontSizes: [12, 14, 16], colorCount: 4, spacingOffScale: [27], transitionRules: 0 },
        };
      case "ui_audit_fix_prompt": return "【UI 审查修复清单】\n- 对比度不足：.meta 文本对比度 2.8:1，建议加深颜色。";
      // 验收审查：分项评分 / 反模板化 / 逐条定位 / 保存对比 / 回灌修复
      case "inspect_design_review": {
        (window.__reviewCalls ||= []).push({ project: args.project, scope: args.scope, pageIndex: args.pageIndex });
        if (window.__reviewFail) throw new Error("读取审查产物失败：目录不可读");
        return window.__reviewReportOverride || {
          presetId: "editorial", overall: 68, grade: "D", ok: false, blocked: true,
          blockingCount: 1, warnCount: 1, checkedAt: "2026-12-18 18:00:00",
          categories: [
            { id: "layout", label: "排版", score: 82, max: 100, status: "warn", blocking: false, summary: "4 档字号 · 1 条建议", findings: [], checkedAt: "2026-12-18 18:00:00" },
            { id: "spacing", label: "间距刻度", score: 70, max: 100, status: "warn", blocking: false, summary: "1 个间距值偏离预设刻度", findings: [{ id: "spacing-off-scale", category: "spacing", severity: "warn", title: "间距不在规范刻度上", detail: "padding 使用了 27px", selector: "div.card", file: "prototype/index.html", line: 12, snippet: "<div class=\"card\" style=\"padding:27px\">", suggestion: "改用 24px 间距刻度。" }], checkedAt: "2026-12-18 18:00:00" },
            { id: "contrast", label: "对比度", score: 55, max: 100, status: "fail", blocking: true, summary: "阻断 1 项", findings: [{ id: "contrast-blocking", category: "contrast", severity: "blocking", title: "文字对比度严重不足", detail: "1.9:1，低于可读底线", selector: "p.subtitle", file: "prototype/index.html", line: 18, snippet: "<p class=\"subtitle\">说明</p>", suggestion: "加深文字颜色到 4.5:1。" }], checkedAt: "2026-12-18 18:00:00" },
            { id: "accessibility", label: "可访问性", score: 90, max: 100, status: "pass", blocking: false, summary: "基本可访问标注齐全", findings: [], checkedAt: "2026-12-18 18:00:00" },
            { id: "responsive", label: "响应式断点", score: 100, max: 100, status: "pass", blocking: false, summary: "viewport 与弹性宽度配置正常", findings: [], checkedAt: "2026-12-18 18:00:00" },
            { id: "tokens", label: "Token 一致性", score: 88, max: 100, status: "warn", blocking: false, summary: "颜色 5 个 · 变量 8 处", findings: [], checkedAt: "2026-12-18 18:00:00" },
          ],
          template: { score: 60, blocked: true, findings: [{ id: "template-purple-gradient", category: "template", severity: "blocking", title: "AI 模板化紫蓝渐变主视觉", detail: "默认紫蓝渐变 + 大标题", selector: ".hero", file: "prototype/index.html", line: 8, snippet: "<div class=\"hero\">", suggestion: "换成业务主色。" }] },
        };
      }
      case "save_design_review": {
        (window.__reviewSaves ||= []).push(args.report);
        return window.__reviewComparisonOverride || {
          previousOverall: 60, currentOverall: 68, overallDelta: 8, hasPrevious: true,
          fixed: ["a11y-image-alt"], added: ["contrast-blocking"], still_open: ["spacing-off-scale"],
        };
      }
      case "load_design_review": return window.__reviewSaved || null;
      case "design_review_fix_prompt": {
        (window.__reviewFixArgs ||= []).push({ pageLabel: args.pageLabel, scope: args.scope, findingCount: (args.report.categories || []).flatMap(c => c.findings || []).length + ((args.report.template || {}).findings || []).length });
        return "【验收审查修复清单】\n1. [blocking] 文字对比度严重不足：p.subtitle（prototype/index.html:18）\n   建议：加深文字颜色到 4.5:1。\n";
      }
      // ---- v2.33.3：本地字幕 / 静音粗剪 / 验收 / 双轨评分 / Hooks 配方 / 重启状态 ----
      case "video_subtitle_generate":
        (window.__subtitleCalls ||= []).push({ path: args.path });
        window.__subtitleCues = [
          { startMs: 0, endMs: 2000, text: "大家好" },
          { startMs: 2000, endMs: 4200, text: "这是本地转写字幕" },
        ];
        return { source: "whisper-local", durationMs: 4200, subtitles: window.__subtitleCues, srtPath: "/Users/demo/Downloads/ForgeVideos/测试视频.srt", jsonPath: "", localOnly: true, note: "本地转写完成（桩）" };
      case "video_subtitle_save":
        (window.__subtitleSave ||= []).push(args.subtitles);
        return { source: "edited", durationMs: 4200, subtitles: args.subtitles, srtPath: "/Users/demo/Downloads/ForgeVideos/测试视频.srt", jsonPath: "", localOnly: true, note: "已保存（桩）" };
      case "video_detect_silence":
        (window.__silenceArgs ||= []).push({ noiseDb: args.noiseDb, minSilenceMs: args.minSilenceMs });
        window.__silences = [{ startMs: 4200, endMs: 5200, durationMs: 1000 }];
        return { path: args.path, durationMs: 6200, noiseDb: args.noiseDb, minSilenceMs: args.minSilenceMs, silences: window.__silences, cutSegments: [], localOnly: true, note: "检测到 1 段静音（桩）" };
      case "video_timeline_preview":
        (window.__previewCuts ||= []).push(args.cuts);
        return { durationMs: args.durationMs, keptSegments: [{ startMs: 0, endMs: 4200 }], keptMs: 4200, removedMs: 1000, subtitles: args.subtitles || [] };
      case "video_cut_export":
        (window.__cutExport ||= []).push({ cuts: args.cuts, burn: args.burnSubtitles });
        return { outputPath: "/Users/demo/Downloads/ForgeVideos/测试视频-粗剪.mp4", srtPath: "/Users/demo/Downloads/ForgeVideos/测试视频-粗剪.srt", jsonPath: "", durationMs: 4200, keptMs: 4200, subtitleCount: (args.subtitles || []).length, localOnly: true };
      case "acceptance_last_report": return window.__verifyReport || null;
      case "acceptance_check_detail": return { check: args.check, stderrTail: "ERROR: build failed", relatedFiles: ["src/App.tsx"], repairHint: "检查 App.tsx 第 12 行" };
      case "acceptance_gate": return window.__verifyReport && !window.__verifyReport.ok ? "本地验收未通过：1 项" : null;
      case "design_review_tracks":
        return { structureScore: 85, visualScore: 72, structure: [{ id: "layout", label: "排版", score: 82, summary: "" }], visual: [{ id: "contrast", label: "对比度", score: 55, summary: "" }], improvements: [{ id: "contrast-blocking", category: "contrast", severity: "blocking", title: "文字对比度严重不足", file: "prototype/index.html", line: 18 }] };
      case "hook_recipes_recommend":
        return [
          { id: "session-project-memory", title: "启动时读取项目记忆与问题记录", stage: "对话", description: "读取 CLAUDE.md 与问题记录", event: "SessionStart", tags: ["memory"], entry: [] },
          { id: "post-tool-verify", title: "改动后执行本地验收", stage: "验收", description: "本地构建 / 测试", event: "PostToolUse", tags: ["verify"], entry: [] },
        ];
      case "hook_recipes_preview":
        (window.__hookPreviewArgs ||= []).push(args.recipeIds);
        return { path: ".claude/settings.json", after: "{\n  \"hooks\": {}\n}", diff: "+ \"SessionStart\": [ ... ]" };
      case "hook_recipes_apply":
        (window.__hookApplyArgs ||= []).push(args.recipeIds);
        return { ok: true, backup: "/Users/demo/Projects/shop/.forge/hooks/backups/settings-1.json", message: "配方已写入，原配置已备份" };
      case "hook_recipes_rollback": return "已从备份恢复配置（桩）";
      case "upgrade_status":
        return window.__upgradeStatus || { state: "running", phase: "building", detail: "正在本地构建", reason: "自升级任务正在运行", queued: false, canForce: true, lock: null, updatedAt: 1 };
      case "upgrade_queue_restart":
        window.__upgradeQueued = true;
        return { state: "running", phase: "building", reason: "已排队", queued: true, canForce: true };
      case "upgrade_cancel":
        window.__upgradeCancelled = true;
        return { state: "cancelled", phase: "", reason: "已取消", queued: false, canForce: false };
      case "upgrade_force_restart": return { state: "done", phase: "", reason: "已强制重启", queued: false, canForce: false };
      default: return null;
    }
  }

  window.__forge = {
    listeners,
    // 模拟 Rust 侧 app.emit('forge://menu', id)
    emit(event, payload) {
      (listeners[event] || []).forEach((cb) => cb({ event, id: 1, payload }));
    },
    setGitRemote(v) { gitRemote = v; },
    getGitRemote() { return gitRemote; },
  };

  // listen() 的 unlisten 由事件插件内部调用，缺了会报 undefined
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = {
    unregisterListener: () => {},
  };

  window.__TAURI_INTERNALS__ = {
    callbacks,
    transformCallback(cb) {
      const id = nextId++;
      callbacks.set(id, cb);
      return id;
    },
    unregisterCallback(id) { callbacks.delete(id); },
    // listen() 返回的 unlisten 会调它；缺了会在卸载监听时报 undefined
    unregisterListener: () => {},
    convertFileSrc: (p) => p,
    invoke: (cmd, args) => Promise.resolve(mock(cmd, args || {})).then((v) => {
      if (v === undefined || v === null) return null;
      // 深拷贝：前端会就地改返回对象，共用一份会串场
      return JSON.parse(JSON.stringify(v));
    }),
  };
})();
"""


DEMO_PAGE = """<!doctype html><html><head><meta charset="utf-8"><style>
  body{margin:0;background:#f4f6fa;font:14px/1.6 -apple-system,"PingFang SC",sans-serif;color:#1a1f2b}
  .head{height:56px;display:flex;align-items:center;padding:0 20px;background:#fff;border-bottom:1px solid #e8ecf3}
  .head b{font-size:16px} .head span{margin-left:auto;color:#3a5bd9;font-size:12px}
  .wrap{padding:20px;max-width:680px;margin:0 auto}
  .hero{background:linear-gradient(135deg,#2b2f3a,#3d4454);color:#fff;border-radius:14px;padding:20px;margin-bottom:16px}
  .hero h1{margin:0 0 6px;font-size:20px} .hero p{margin:0;opacity:.75;font-size:12px}
  .card{display:flex;justify-content:space-between;background:#fff;border:1px solid #e8ecf3;border-radius:10px;padding:12px 14px;margin-top:10px}
  .tag{color:#3a5bd9;background:#eef2ff;border-radius:4px;padding:1px 7px;font-size:11px}
</style></head><body>
  <div class="head"><b>测试项目</b><span>Vite 预览</span></div>
  <div class="wrap">
    <div class="hero"><h1>首页标题</h1><p>这是 UI 复刻后的页面预览（冒烟桩数据）</p></div>
    <div class="card"><span>条目 1-1 基础框架</span><span class="tag">进行中</span></div>
    <div class="card"><span>条目 1-2 数据展示</span><span class="tag">待开始</span></div>
    <div class="card"><span>条目 1-3 交互反馈</span><span class="tag">已完成</span></div>
  </div>
</body></html>"""


class DistHandler(SimpleHTTPRequestHandler):
    def do_GET(self):
        if self.path.split("?")[0] == "/preview-demo.html":
            body = DEMO_PAGE.encode("utf-8")
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        super().do_GET()


def serve_dist():
    handler = partial(DistHandler, directory=str(DIST))
    httpd = ThreadingHTTPServer(("127.0.0.1", 0), handler)
    threading.Thread(target=httpd.serve_forever, daemon=True).start()
    return httpd


def shot(page, name):
    path = OUT / f"{name}.png"
    page.screenshot(path=str(path))
    print(f"  ✓ {path.relative_to(ROOT)}")


def main():
    if not (DIST / "index.html").exists():
        sys.exit("dist 不存在，先跑 npm run build")

    OUT.mkdir(parents=True, exist_ok=True)
    httpd = serve_dist()
    url = f"http://127.0.0.1:{httpd.server_address[1]}/index.html"

    with sync_playwright() as p:
        browser = p.chromium.launch()
        page = browser.new_page(viewport={"width": 1360, "height": 860}, device_scale_factor=2)
        errors = []
        page.on("pageerror", lambda e: errors.append(str(e)))
        page.add_init_script(STUB)
        page.goto(url)
        page.wait_for_timeout(900)
        shot(page, "01-主界面")

        # 设置页：新加的「检查更新」按钮 + 版本号
        page.click("#settingsBtn")
        page.wait_for_timeout(400)
        shot(page, "02-设置页")
        # 设置页可直达日志中心：关闭设置弹窗并切到日志页
        assert page.query_selector("#openLogCenter"), "设置页应有日志中心入口"
        page.click("#openLogCenter")
        page.wait_for_selector(".log-view .log-filters", timeout=3000)
        assert page.query_selector(".overlay") is None, "跳转日志中心后设置弹窗应关闭"
        assert page.eval_on_selector('.tab[data-tab="logs"]', "el => el.classList.contains('active')"), "应切到日志页"
        page.click('.tab[data-tab="chat"]')
        page.click("#settingsBtn")
        page.wait_for_timeout(150)
        # 设置里切换主题：侧栏主题图标必须重新渲染成 SVG，不能把 HTML 当文本显示
        page.click('.theme-seg .seg-btn[data-theme-mode="dark"]')
        page.wait_for_timeout(150)
        theme_btn = page.evaluate("""() => {
          const b = document.getElementById('themeBtn');
          return { hasSvg: !!b.querySelector('svg'), text: b.textContent.trim(), html: b.innerHTML.slice(0, 20) };
        }""")
        assert theme_btn["hasSvg"], f"切换主题后主题按钮应保留 SVG 图标: {theme_btn}"
        assert "<svg" not in theme_btn["text"], f"主题按钮不能把 SVG 源码当文本显示: {theme_btn['text']}"
        page.click('.theme-seg .seg-btn[data-theme-mode="light"]')
        page.wait_for_timeout(150)
        # 开发者工具路径：可录入、可自动检测
        assert page.eval_on_selector("#setWechatDevtools", "el => el.value").endswith("cli")
        assert page.eval_on_selector("#setHbuilderx", "el => el.value").endswith("cli")
        page.click("#detectWechatDevtools")
        page.wait_for_timeout(200)
        page.keyboard.press("Escape")
        page.evaluate("document.querySelector('.overlay')?.remove()")

        # 去掉启动自动弹出的更新提醒：改为手动检查更新再验证弹窗内容
        assert page.query_selector(".upd-overlay") is None, "启动时不应再自动弹更新提醒"
        page.evaluate("window.__forge.emit('forge://menu', 'check-update')")
        try:
            page.wait_for_selector(".upd-overlay", timeout=4000)
            page.wait_for_timeout(300)
            has_inapp = page.eval_on_selector("#updDl", "el => !!el")
            channel_default = page.eval_on_selector("#updChannel", "el => el.value")
            channel_values = page.eval_on_selector_all("#updChannel option", "els => els.map((e) => e.value)")
            assert "gitee" in channel_values, f"更新弹窗应提供 Gitee 镜像线路: {channel_values}"
            print(f"  · 更新弹窗: 无 asset_url 时仍有「立即更新」={has_inapp}，默认线路={channel_default}，线路={channel_values}")
            assert has_inapp, "应用内更新按钮不应依赖 Release 是否已附安装包"
            assert channel_default == "github", f"默认应为 GitHub: {channel_default}"
            shot(page, "03-自动更新弹窗")
            # 用户可自主选择线路，选择结果原样传给 Rust，不再自动切换
            page.select_option("#updChannel", "ghfast")
            page.click("#updDl")
            page.wait_for_function("() => window.__lastUpdateChannel != null", timeout=5000)
            assert page.evaluate("window.__lastUpdateChannel") == "ghfast", "应按用户所选线路更新"
            prog_visible = page.eval_on_selector("#updProg", "el => !el.hidden")
            prog_text = page.eval_on_selector("#updProgText", "el => el.textContent")
            print(f"  · 更新进度区可见={prog_visible} 文案={prog_text}")
            assert prog_visible and prog_text, "点击立即更新后必须显示进度/状态"
            shot(page, "16-自动更新-进度与失败提示")
            page.click("#updLater")
            page.wait_for_timeout(200)
        except Exception as e:
            print("  ! 自动更新弹窗测试失败:", repr(e))
            raise

        # 任务中心（右侧主页面，不是弹窗）：自升级开关 / 待办 / 已办 / 失败&取消 / 分类 / 日志归档 / 失败项重新启动
        page.evaluate("""() => {
          window.__localBugs = []; window.__selfUpgradeCalls = []; window.__localInsightCalls = []; window.__todoCalls = [];
          window.__localInsightsOverride = { bugCollect: true, wheelCollect: true };
          window.__todos = []; window.__taskList = []; window.__taskRemoved = [];
          window.__selfUpgradeState = {
            available: true, enabled: false, phase: "idle", message: "", detail: "",
            sourceDir: "/Users/demo/forge-app", items: [], proposalId: "", selectedIds: [],
            oldVersion: "2.31.2", newVersion: "", intro: [], result: "", error: "", bundlePath: "", phaseStartedAt: 0,
          };
        }""")
        page.evaluate("window.dispatchEvent(new ErrorEvent('error', { message: '桩错误：本地收集测试', filename: 'stub.js', lineno: 1 }))")
        page.wait_for_function("() => (window.__localBugs || []).some(b => b.kind === 'js-error' && b.message.includes('本地收集测试'))", timeout=2000)
        assert page.evaluate("window.__localBugs.some(b => b.context && b.context.includes('stub.js:1'))"), "bug 收集应记录上下文"
        # 入口在侧栏底部「工具库」上方，内容在右侧主页面渲染，不再是抽屉/弹窗
        entry_ok = page.evaluate("""() => {
          const t = document.getElementById('taskCenterBtn');
          const l = document.getElementById('toolLibBtn');
          if (!t || !l) return { ok: false, reason: 'missing' };
          const tr = t.getBoundingClientRect(), lr = l.getBoundingClientRect();
          return {
            ok: !!t.closest('.sidebar-foot') && tr.bottom <= lr.top + 2 && tr.width > 100,
            taskTop: Math.round(tr.top), toolTop: Math.round(lr.top),
            oldTopBtn: !!document.querySelector('.side-project .side-task-btn, .sidebar-actions + .side-task-btn'),
          };
        }""")
        assert entry_ok["ok"], f"任务中心入口应在侧栏底部工具库上方: {entry_ok}"
        page.click("#taskCenterBtn")
        page.wait_for_selector(".tc-page", timeout=3000)
        assert page.query_selector("#taskDrawer") is None and page.query_selector("#taskMask") is None, "任务中心不应再使用弹窗/抽屉"
        assert "任务中心" in page.inner_text("#viewContainer"), "任务中心应显示在右侧主面板"
        assert page.query_selector(".tc-selfup #setSelfUpgrade") is not None, "自升级开关应在任务中心内"
        assert page.query_selector("#settingsBtn") is not None
        # 设置页不再保留自升级开关
        page.wait_for_timeout(200)
        assert not page.eval_on_selector(
            ".tc-selfup #setSelfUpgrade", "el => el.checked"
        ), "自升级默认关闭"
        assert page.is_checked(".tc-selfup #setBugCollect"), "bug 收集默认开启"
        assert page.is_checked(".tc-selfup #setWheelCollect"), "轮子沉淀默认开启"
        page.wait_for_function("() => document.querySelector('#suInsightsCount')?.textContent.includes('1 条 bug')", timeout=3000)
        page.click(".tc-insights-details > summary")
        page.wait_for_timeout(150)
        page.click(".tc-selfup #setBugCollect")
        page.wait_for_function("() => (window.__localInsightCalls || []).some(c => c.bugCollect === false)", timeout=2000)
        page.click(".tc-selfup #setBugCollect")
        page.wait_for_function("() => (window.__localInsightCalls || []).some(c => c.bugCollect === true)", timeout=2000)
        page.click(".tc-selfup #setWheelCollect")
        page.wait_for_function("() => (window.__localInsightCalls || []).some(c => c.wheelCollect === false)", timeout=2000)
        page.click(".tc-selfup #setWheelCollect")
        page.wait_for_function("() => (window.__localInsightCalls || []).some(c => c.wheelCollect === true)", timeout=2000)
        # 开启自升级同样需要二次确认防误触：点一次弹确认，取消保持关闭；再次确认才开启
        page.click(".tc-selfup .su-switch")
        page.wait_for_selector(".tc-confirm-overlay", timeout=2000)
        assert "开启自升级" in page.inner_text(".tc-confirm-overlay")
        assert page.evaluate("document.activeElement?.id === 'tcConfirmCancel'"), "开启确认框默认焦点应在取消"
        assert not page.evaluate("(window.__selfUpgradeCalls || []).some(c => c.cmd === 'set_enabled' && c.enabled === true)"), "确认前不应开启自升级"
        page.click("#tcConfirmCancel")
        page.wait_for_function("() => !document.querySelector('.tc-confirm-overlay')", timeout=2000)
        assert not page.eval_on_selector(".tc-selfup #setSelfUpgrade", "el => el.checked"), "取消确认后应保持关闭"
        page.click(".tc-selfup .su-switch")
        page.wait_for_selector(".tc-confirm-overlay", timeout=2000)
        page.click("#tcConfirmOk")
        page.wait_for_function("() => (window.__selfUpgradeCalls || []).some(c => c.cmd === 'set_enabled' && c.enabled === true)", timeout=2000)
        page.wait_for_function("() => document.querySelector('#suPhase')?.textContent.includes('待嗅探')", timeout=2000)
        page.wait_for_selector("#suSniffNow", timeout=2000)
        page.click("#suSniffNow")
        page.wait_for_function("() => document.querySelector('#suPhase')?.textContent.includes('嗅探中')", timeout=2000)
        page.wait_for_function("() => { const el = document.querySelector('#suProgress'); return el && !el.hidden && document.querySelector('#suProgressBar')?.style.width === '18%'; }", timeout=2000)
        # 关闭自升级需要确认，防误触：点一次先弹确认，取消后保持开启；确认后才关闭
        page.click(".tc-selfup .su-switch")
        page.wait_for_selector(".tc-confirm-overlay", timeout=2000)
        assert page.evaluate("!!document.querySelector('#tcConfirmCancel') && document.activeElement?.id === 'tcConfirmCancel'"), "关闭确认框默认焦点应在取消"
        assert not page.evaluate("(window.__selfUpgradeCalls || []).some(c => c.cmd === 'set_enabled' && c.enabled === false)"), "确认前不应关闭自升级"
        page.click("#tcConfirmCancel")
        page.wait_for_function("() => !document.querySelector('.tc-confirm-overlay')", timeout=2000)
        assert page.eval_on_selector(".tc-selfup #setSelfUpgrade", "el => el.checked"), "取消确认后自升级应保持开启"
        page.click(".tc-selfup .su-switch")
        page.wait_for_selector(".tc-confirm-overlay", timeout=2000)
        page.click("#tcConfirmOk")
        page.wait_for_function("() => (window.__selfUpgradeCalls || []).some(c => c.cmd === 'set_enabled' && c.enabled === false)", timeout=2000)
        assert not page.eval_on_selector(".tc-selfup #setSelfUpgrade", "el => el.checked"), "确认关闭后开关应关闭"
        page.wait_for_timeout(150)
        # 再开启，准备看板数据（同样需要确认）
        page.click(".tc-selfup .su-switch")
        page.wait_for_selector(".tc-confirm-overlay", timeout=2000)
        page.click("#tcConfirmOk")
        page.wait_for_function("() => (window.__selfUpgradeCalls || []).filter(c => c.cmd === 'set_enabled' && c.enabled === true).length >= 2", timeout=2000)
        # 模拟：自升级待办（跨分类 + 未开始/进行中）+ 工具任务（运行中/失败/取消/已完成）
        page.evaluate("""() => {
          const now = Date.now();
          window.__todos = [
            { id: "t1", title: "新功能 A", summary: "修复高频超时", category: "feature", features: ["显示心跳", "自动重试"], changes: ["src/main.js"], source: "find-skills", effort: "small", status: "todo", selected: false, attempts: 0, lastError: "", logId: "", createdAt: now - 4000, updatedAt: now - 1 },
            { id: "t2", title: "工具 B", summary: "统一工具任务中心", category: "tool", features: ["任务面板"], changes: ["src-tauri"], source: "本地 bug", effort: "medium", status: "todo", selected: false, attempts: 0, lastError: "", logId: "", createdAt: now - 3000, updatedAt: now - 2 },
            { id: "t3", title: "修复 C", summary: "修复自我迭代超时", category: "bugfix", features: ["显示进度条"], changes: ["src-tauri"], source: "本地 bug", effort: "small", status: "failed", selected: false, attempts: 1, lastError: "自我迭代超时（超过 60 分钟），已停止", logId: "log-fail-1", createdAt: now - 2000, updatedAt: now - 3 },
            { id: "t4", title: "优化 D", summary: "优化构建流程", category: "optimize", features: ["更细日志"], changes: ["src-tauri"], source: "find-skills", effort: "small", status: "todo", selected: false, attempts: 0, lastError: "", logId: "", createdAt: now - 1000, updatedAt: now - 4 },
            { id: "t5", title: "已办 E", summary: "上一轮完成", category: "feature", features: [], changes: [], source: "", effort: "small", status: "done", selected: false, attempts: 1, lastError: "", logId: "", newVersion: "2.32.1", result: "已完成并构建", completedAt: now - 5, createdAt: now - 5000, updatedAt: now - 5 },
            { id: "t6", title: "进行中 F", summary: "正在实现中", category: "tool", features: [], changes: [], source: "", effort: "small", status: "running", selected: true, attempts: 1, lastError: "", logId: "log-live-1", createdAt: now - 500, updatedAt: now - 6 },
          ];
          window.__taskList = [
            { id: "tr-run", seq: 13, kind: "blender", label: "渲染台灯白模对比", project: "", status: "running", stage: "正在渲染第 2/4 帧", progress: 42, startedAt: now - 8000, updatedAt: now, progressLabel: "渲染中" },
            { id: "tr-fail", seq: 12, kind: "sculta", label: "Sculta 建模", project: "", status: "failed", stage: "失败", startedAt: now - 30000, durationMs: 21000, error: { code: "missing_dependency", title: "缺少依赖", message: "未检测到 Sculta CLI", suggestion: "点「打开工具」安装 Sculta 引擎后再重试", retryable: true }, retry: { command: "sculta_generate", args: { prompt: "台灯" } } },
            { id: "tr-cancel", seq: 11, kind: "video", label: "短视频解析导出", project: "", status: "cancelled", stage: "已取消", startedAt: now - 40000, durationMs: 5000, retry: { command: "video_parse", input: "https://example.com/v" } },
            { id: "tr-done", seq: 10, kind: "video", label: "短视频解析导出", project: "", status: "done", stage: "已完成", summary: "导出 1 个视频到 Downloads/ForgeVideos", startedAt: now - 60000, durationMs: 12000 },
          ];
          window.__selfUpgradeState = {
            available: true, enabled: true, phase: "pending_confirm", proposalId: "su-todo-1",
            message: "嗅探到 2 项新候选，已自动加入待办并暂停嗅探", detail: "", sourceDir: "/Users/demo/forge-app",
            items: [], selectedIds: [], oldVersion: "2.32.0", newVersion: "", intro: [], result: "", error: "", bundlePath: "",
            phaseStartedAt: now - 3000,
          };
        }""")
        page.wait_for_timeout(1700)
        page.click("#tcRefresh")
        page.wait_for_timeout(300)
        # 不再自动弹窗
        assert page.query_selector(".su-todo-overlay") is None and page.query_selector(".su-pick-overlay") is None and page.query_selector(".su-intro-overlay") is None, "不应自动弹旧弹窗"
        # 任务中心 tab：待办 / 已办 / 失败 & 取消
        tabs = page.eval_on_selector_all(".tc-ftab", "els => els.map(e => e.textContent.replace(/\\s+/g,' ').trim())")
        assert len(tabs) == 3 and "待办" in tabs[0] and "已办" in tabs[1] and "失败" in tabs[2] and "取消" in tabs[2], f"任务中心 tab 应为 待办/已办/失败&取消: {tabs}"
        assert tabs[0].endswith("5") and tabs[1].endswith("2") and tabs[2].endswith("3"), f"tab 数量不对: {tabs}"
        # 待办 tab：按分类分组，未开始 / 进行中 状态
        todo_view = page.inner_text("#tcMain")
        for want in ["功能类", "工具类", "优化类", "工具任务 · Blender 3D"]:
            assert want in todo_view, f"待办 tab 缺少分类「{want}」: {todo_view[:400]}"
        assert "未开始" in todo_view and "进行中" in todo_view, "待办中应区分未开始 / 进行中状态"
        assert page.query_selector('.tc-check[data-todo-id="t6"]:disabled') is not None, "进行中的待办不应可勾选"
        page.wait_for_function("() => document.querySelector('#tcStartBtn') && document.querySelector('#tcStartBtn').disabled", timeout=2000)
        page.click('.tc-check[data-todo-id="t1"]')
        page.wait_for_function("() => (window.__todoCalls || []).some(c => c.cmd === 'toggle' && c.id === 't1' && c.selected === true)", timeout=2000)
        page.click('.tc-check[data-todo-id="t4"]')
        page.wait_for_function("() => document.querySelector('#tcStartBtn')?.textContent.includes('2 项')", timeout=3000)
        page.wait_for_timeout(200)
        shot(page, "02b-任务中心-待办分类与勾选")
        page.click("#tcStartBtn")
        page.wait_for_function("() => (window.__todoCalls || []).some(c => c.cmd === 'start' && JSON.stringify([...c.ids].sort()) === JSON.stringify(['t1','t4']))", timeout=2000)
        page.wait_for_function("() => document.querySelector('.tc-selfup')?.textContent.includes('自我迭代中')", timeout=3000)
        page.wait_for_function("() => document.querySelector('#suProgressBar')?.style.width === '55%'", timeout=3000)
        us_text = page.inner_text("#usStatus")
        assert "运行中" in us_text and "building" in us_text, f"重启状态区应展示自升级任务状态与阶段: {us_text}"
        page.click('[data-tc-act="upgrade-queue"]')
        page.wait_for_function("() => !!window.__upgradeQueued", timeout=2000)
        assert "已排队" in page.inner_text("#usStatus"), "运行中重启应排队而不是直接失败"
        page.click('[data-tc-act="upgrade-cancel"]')
        page.wait_for_function("() => !!window.__upgradeCancelled", timeout=2000)
        shot(page, "02b3-任务中心-重启状态机")
        # 已办 tab：已完成 + 结果 / 版本号，按分类
        page.click('.tc-ftab[data-id="done"]')
        page.wait_for_function("() => document.querySelector('#tcMain')?.textContent.includes('已完成')", timeout=2000)
        done_view = page.inner_text("#tcMain")
        assert "功能类" in done_view and "已办 E" in done_view and "2.32.1" in done_view, f"已办 tab 应显示已完成结果: {done_view[:300]}"
        assert "工具任务 · 短视频" in done_view and "短视频解析导出" in done_view, f"已办应包含已完成工具任务: {done_view[:400]}"
        shot(page, "02b2-任务中心-已办")
        # 失败 & 取消 tab：分类 + 失败原因 + 重新启动
        page.click('.tc-ftab[data-id="failed"]')
        page.wait_for_function("() => document.querySelector('#tcMain')?.textContent.includes('失败原因')", timeout=2000)
        fail_view = page.inner_text("#tcMain")
        for want in ["Bug 类", "工具任务 · Sculta 3D", "工具任务 · 短视频"]:
            assert want in fail_view, f"失败 tab 缺少分类「{want}」: {fail_view[:400]}"
        assert "失败" in fail_view and "已取消" in fail_view and "自我迭代超时" in fail_view, "失败&取消 tab 应显示状态与原因"
        assert page.query_selector('.tc-row.todo.status-failed .tc-check[data-todo-id="t3"]') is not None, "失败待办应可多选"
        assert page.query_selector('.tc-row.todo.status-failed .tc-check[data-todo-id="t3"]:disabled') is None, "失败待办复选框不应禁用"
        assert page.query_selector('.tc-row.todo.status-failed .tc-restart') is not None, "失败待办应有重新启动按钮"
        assert page.query_selector('.tc-row.tool.status-failed [data-tc-act="retry-task"]') is not None, "失败工具任务应有重新启动按钮"
        assert page.query_selector('.tc-row.tool.status-cancelled [data-tc-act="retry-task"]') is not None, "取消任务应有重新启动按钮"
        # 失败项多选 + 排队按钮：勾选后点「重新迭代所选」
        page.click('.tc-row.todo.status-failed .tc-check[data-todo-id="t3"]')
        page.wait_for_function("() => (window.__todoCalls || []).some(c => c.cmd === 'toggle' && c.id === 't3' && c.selected === true)", timeout=2000)
        page.wait_for_function("() => document.querySelector('#tcStartBtn')?.textContent.includes('重新迭代所选')", timeout=2000)
        shot(page, "02b3-任务中心-失败与取消")
        page.click('.tc-row.todo.status-failed .tc-restart')
        page.wait_for_function("() => (window.__todoCalls || []).some(c => c.cmd === 'retry' && c.id === 't3')", timeout=2000)
        page.wait_for_function('() => document.querySelector(`.tc-ftab[data-id="todo"]`)?.classList.contains("active")', timeout=3000)
        page.wait_for_function("() => document.querySelector('#tcMain')?.textContent.includes('修复 C')", timeout=3000)
        # 日志归档在任务中心内（内嵌视图，不是弹窗）
        page.click("#tcLogsToggle")
        page.wait_for_selector(".tc-logs-view .su-log-row", timeout=3000)
        page.wait_for_function("() => document.querySelectorAll('.tc-logs-view .su-log-row').length >= 2", timeout= 3000)
        detail_text = page.inner_text("#tcLogDetail")
        for want in ["触发原因", "思考过程", "工具调用", "发现候选", "用户选择", "改进总结"]:
            assert want in detail_text, f"任务中心日志详情应包含「{want}」: {detail_text[:300]}"
        assert page.evaluate("document.querySelectorAll('#tcLogDetail script').length === 0"), "日志里的 HTML 必须转义"
        assert "<script>" in page.inner_text("#tcLogDetail .su-log-ev.thinking"), "思考内容里的脚本标签应以文本显示"
        page.wait_for_timeout(200)
        shot(page, "02d-任务中心-嗅探日志")
        page.click('.tc-logs-view .su-log-row[data-id="log-fail-1"]')
        page.wait_for_function("() => document.querySelector('#tcLogDetail .su-log-retry')", timeout= 3000)
        page.click("#tcLogDetail .su-log-retry")
        page.wait_for_function("() => (window.__todoCalls || []).some(c => c.cmd === 'retry_log' && c.id === 'log-fail-1')", timeout= 2000)
        # 回到任务列表，新版本构建完成后在任务中心内联确认更新（不弹窗）
        page.click("#tcLogsToggle")
        page.wait_for_selector(".tc-status-tabs", timeout=2000)
        page.evaluate("""() => {
          for (const t of window.__todos) { if (t.id === 't1' || t.id === 't4') { t.status = 'done'; t.newVersion = '2.33.0'; t.result = '已实现并构建'; t.completedAt = Date.now(); } }
          window.__selfUpgradeState = {
            ...window.__selfUpgradeState, phase: "pending_update", oldVersion: "2.32.0", newVersion: "2.33.0",
            selectedIds: ["t1", "t4"],
            items: [
              { id: "t1", title: "新功能 A", summary: "修复高频超时", features: ["显示心跳", "自动重试"], changes: [], source: "", effort: "small", category: "feature" },
              { id: "t4", title: "优化 D", summary: "优化构建流程", features: ["更细日志"], changes: [], source: "", effort: "small", category: "optimize" },
            ],
            intro: ["新功能 A：修复高频超时", "优化 D：优化构建流程"],
            result: "已实现 A / D 并构建完成", error: "",
            message: "新版本 v2.33.0 已在本机构建完成，等待确认更新", phaseStartedAt: Date.now(),
          };
        }""")
        page.wait_for_function("() => { const b = document.querySelector('#tcNewVersionBox'); return b && !b.hidden && b.textContent.includes('v2.33.0'); }", timeout=4000)
        nv_text = page.inner_text("#tcNewVersionBox")
        assert "新功能 A" in nv_text and "优化 D" in nv_text and "工具 B" not in nv_text, f"任务中心新版本说明应只介绍本轮勾选功能: {nv_text}"
        assert page.query_selector(".su-intro-overlay") is None, "确认更新不应弹窗，应在任务中心内联展示"
        page.wait_for_timeout(200)
        shot(page, "02c-任务中心-新版本确认")
        page.click("#tcUpdateConfirm")
        page.wait_for_function("() => (window.__selfUpgradeCalls || []).some(c => c.cmd === 'install_update')", timeout=2000)
        page.wait_for_timeout(200)
        page.evaluate("document.querySelectorAll('.overlay').forEach(el => el.remove()); window.__todos = []; window.__taskList = []; window.__selfUpgradeState = { available: true, enabled: false, phase: 'idle', message: '', detail: '', sourceDir: '/Users/demo/forge-app', items: [], proposalId: '', selectedIds: [], oldVersion: '', newVersion: '', intro: [], result: '', error: '', bundlePath: '', phaseStartedAt: 0 };")
        page.click("#taskCenterBack")
        page.wait_for_function("() => !document.querySelector('.tc-page')", timeout=3000)
        print("  · 任务中心: 右侧主页面不弹窗、入口在工具库上方、自升级开关移入并防误触确认、嗅探自动进待办、待办/已办/失败&取消分 tab + 分类、未开始/进行中/已完成状态、失败&取消重新启动、日志内嵌归档、新版本内联确认更新正常")

        # 从菜单触发手动检查，验证无新版时也弹（这里桩仍返回有新版，看的是入口通不通）
        page.evaluate("window.__forge.emit('forge://menu', 'check-update')")
        page.wait_for_timeout(800)
        shot(page, "04-菜单手动检查")
        page.keyboard.press("Escape")

        # 原型页：底部指令条 + iframe 预览
        page.click(".project-item")
        page.wait_for_timeout(700)
        # 项目标题栏上下要留出空间（此前 3 行标题被 56px 固定高度挤得贴边）
        topbar_pad = page.evaluate("""() => {
          const t = document.querySelector('.topbar');
          const cs = getComputedStyle(t);
          return {
            pt: parseFloat(cs.paddingTop), pb: parseFloat(cs.paddingBottom),
            clientH: t.clientHeight, scrollH: t.scrollHeight,
          };
        }""")
        assert topbar_pad["pt"] >= 8 and topbar_pad["pb"] >= 8, f"标题栏上下应有留白: {topbar_pad}"
        assert topbar_pad["scrollH"] <= topbar_pad["clientH"] + 1, f"标题栏内容不应被裁切: {topbar_pad}"
        page.click('.tab[data-tab="proto"]')
        page.wait_for_timeout(900)
        assert page.eval_on_selector("#protoToUi", "el => !!el"), "原型页应有「生成 UI 设计页」入口"

        # 验收审查：原型结果页入口 → 分项评分卡 / 反模板化告警 / 逐条定位 / 保存对比 / 回灌修复
        assert page.eval_on_selector("#protoReviewBtn", "el => !!el"), "原型结果页应有「验收审查」按钮"
        page.click("#protoReviewBtn")
        page.wait_for_selector(".dr-modal .dr-summary", timeout=4000)
        dr_args = page.evaluate("window.__reviewCalls[0]")
        assert dr_args["scope"] == "proto" and dr_args["project"] == "/Users/demo/Projects/shop", dr_args
        assert page.eval_on_selector_all(".dr-card", "els => els.length") == 6, "应输出 6 项分项评分卡"
        card_text = page.inner_text(".dr-cards")
        for want in ["排版", "间距刻度", "对比度", "可访问性", "响应式断点", "Token 一致性"]:
            assert want in card_text, f"评分卡缺少「{want}」: {card_text}"
        assert "AI 模板化紫蓝渐变主视觉" in page.inner_text(".dr-template"), "应展示反模板化告警"
        assert page.eval_on_selector_all(".dr-issue", "els => els.length") == 3, "三条问题都应逐条列出"
        assert "prototype/index.html : L18" in page.inner_text(".dr-issue.sev-blocking .dr-loc"), "问题应标注文件与行号"
        assert "+8 分" in page.inner_text(".dr-delta"), "展示与上次报告的评分对比"
        assert "已修复 1 项" in page.inner_text(".dr-compare"), "展示修复对比"
        page.wait_for_selector(".dr-dual .dr-track-row", timeout=3000)
        dual_text = page.inner_text(".dr-dual")
        assert "结构还原" in dual_text and "视觉规范" in dual_text, f"应展示双轨评分: {dual_text}"
        assert "改进清单" in dual_text and "文字对比度严重不足" in dual_text, f"应展示改进清单: {dual_text}"
        shot(page, "08a2-原型-双轨自检评分")
        page.evaluate("""() => { window.__copied = ''; navigator.clipboard.writeText = (t) => { window.__copied = t; window.__copiedText = String(t); return Promise.resolve(); }; }""")
        page.click('.dr-body .dr-issue.sev-blocking [data-dr-act="locate"]')
        page.wait_for_function("() => window.__copied.includes('prototype/index.html:18')", timeout=3000)
        # 单条回填只带一条问题，整份回填带全部三条
        page.click('.dr-body .dr-issue.sev-blocking [data-dr-act="fix"]')
        page.wait_for_function("() => (window.__reviewFixArgs || []).length === 1", timeout=3000)
        assert page.evaluate("window.__reviewFixArgs[0].findingCount") == 1, "单条回填只应包含这一条问题"
        page.click('.tab[data-tab="proto"]')
        page.click("#protoReviewBtn")
        page.wait_for_selector(".dr-modal .dr-summary", timeout=4000)
        page.click("#drFixAll")
        page.wait_for_function("() => (window.__reviewFixArgs || []).length === 2", timeout=3000)
        assert page.evaluate("window.__reviewFixArgs[1].findingCount") == 3, "一键回填应包含全部问题"
        shot(page, "08a-原型-验收审查回灌")
        fix_args = page.evaluate("window.__reviewFixArgs[1]")
        assert fix_args["scope"] == "proto", fix_args
        assert "验收审查修复清单" in page.eval_on_selector("#promptInput", "el => el.value"), "修复提示词应回填到对话输入框"
        page.click('.tab[data-tab="proto"]')
        page.wait_for_timeout(300)

        # 标签 + 说明：两种补充需求的表现形式（编号钉 / 粉色虚线说明框）
        page.evaluate("""window.__protoTags = [
          { id: 't1', kind: 'pin', text: '点击提交后校验手机号并跳转到订单详情页', x: 0.42, y: 0.35, anchorSelector: '.hero', anchorLabel: '', createdAt: '2026-12-15 09:00' },
          { id: 'n1', kind: 'note', text: '1、显示用户头像和昵称\\n2、点击可查看条形数据', x: 0.68, y: 0.62, createdAt: '2026-12-15 09:05', source: 'auto', page: '首页' },
        ]""")
        page.click('.tab[data-tab="chat"]')
        page.wait_for_timeout(400)
        page.click('.tab[data-tab="proto"]')
        page.wait_for_timeout(900)
        assert page.eval_on_selector("#protoAddTag", "el => !!el"), "原型页右侧应有「添加标签」"
        assert page.eval_on_selector("#protoAddNote", "el => !!el"), "原型页右侧应有「添加说明」"
        tag_in_actions = page.evaluate("!!document.querySelector('.pb-actions #protoAddTag') && !!document.querySelector('.pb-actions #protoAddNote')")
        assert tag_in_actions, "「添加标签 / 添加说明」按钮应在展示区标题栏右侧操作区"
        page.wait_for_selector(".proto-pin", timeout=5000)
        page.wait_for_selector(".proto-note", timeout=5000)
        assert page.eval_on_selector_all(".proto-pin", "els => els.length") == 1
        assert page.eval_on_selector_all(".proto-note", "els => els.length") == 1
        assert page.eval_on_selector(".proto-note", "el => el.classList.contains('is-auto') && el.dataset.source === 'auto'"), "自动提炼的标签要有来源标记"
        page.wait_for_function(
            "window.__protoTagsSaved && window.__protoTagsSaved.some((t) => t.id === 't1' && t.kind === 'pin' && t.anchorSelector && t.anchorSelector.includes('hero') && t.anchorLabel && t.anchorLabel.includes('测试项目'))",
            timeout=5000,
        )
        pin_left = page.eval_on_selector(".proto-pin", "el => parseFloat(el.style.left)")
        assert 0 < pin_left < 100, f"标签钉应吸附到元素上方，实际 {pin_left}%"
        note_text = page.eval_on_selector(".proto-note", "el => el.textContent")
        assert "显示用户头像和昵称" in note_text and "点击可查看条形数据" in note_text, note_text
        note_border = page.eval_on_selector(".proto-note", "el => getComputedStyle(el).borderTopStyle")
        assert note_border == "dashed", f"说明应为虚线文本框，实际 {note_border}"
        assert page.evaluate("document.querySelectorAll('.proto-note textarea').length") == 0, "已保存的说明默认应是只读文本框"
        page.hover(".proto-pin")
        page.wait_for_timeout(200)
        shot(page, "05b-原型页-标签与说明")

        # 标题按钮「添加说明」：正中间带蒙版输入框，Enter 保存后变回文本框
        page.click("#protoAddNote")
        page.wait_for_selector(".proto-tag-mask", timeout=5000)
        page.wait_for_selector(".proto-note.is-new .proto-note-input", timeout=5000)
        draft_pos = page.evaluate("""() => {
          const el = document.querySelector('.proto-note.is-new');
          return { left: parseFloat(el.style.left), top: parseFloat(el.style.top) };
        }""")
        assert abs(draft_pos["left"] - 50.0) < 0.5 and abs(draft_pos["top"] - 50.0) < 0.5, f"标题按钮新增说明应在正中间：{draft_pos}"
        assert page.evaluate("document.activeElement && document.activeElement.classList.contains('proto-note-input')"), "新增说明应自动聚焦输入框"
        page.fill(".proto-note.is-new .proto-note-input", "标题按钮新增的说明")
        page.keyboard.press("Enter")
        page.wait_for_function("window.__protoTagsSaved && window.__protoTagsSaved.length === 3", timeout=5000)
        page.wait_for_timeout(200)
        assert page.evaluate("!document.querySelector('.proto-tag-mask')"), "Enter 保存后蒙版应消失"
        assert page.evaluate("document.querySelectorAll('.proto-note textarea').length") == 0, "保存后应显示为只读文本框"
        assert page.eval_on_selector_all(".proto-note", "els => els.length") == 2
        assert page.evaluate("window.__protoTagsSaved[2].kind") == "note"

        # 展示区空白右键（iframe 外，非元素）：只能添加说明，不能添加标签
        ctx = page.evaluate("""() => {
          const canvas = document.querySelector('.proto-canvas');
          const frame = document.getElementById('protoFrame').getBoundingClientRect();
          const ev = new MouseEvent('contextmenu', {
            bubbles: true, cancelable: true,
            clientX: frame.left + frame.width * 0.6,
            clientY: frame.top + frame.height * 0.5,
          });
          canvas.dispatchEvent(ev);
          return { prevented: ev.defaultPrevented };
        }""")
        assert ctx["prevented"], "展示区内右键应压掉浏览器默认菜单"
        page.wait_for_selector(".proto-ctx-menu", timeout=5000)
        menu_labels = page.eval_on_selector_all(".proto-ctx-menu .ctx-item", "els => els.map((e) => e.textContent.trim())")
        assert menu_labels == ["添加说明"], f"非元素区域右键只能添加说明，实际 {menu_labels}"
        page.locator(".proto-ctx-menu .ctx-item").nth(0).click()
        page.wait_for_selector(".proto-tag-mask", timeout=5000)
        page.wait_for_selector(".proto-note.is-new .proto-note-input", timeout=5000)
        page.fill(".proto-note.is-new .proto-note-input", "右键新增说明第一行\n右键新增说明第二行")
        page.keyboard.press("Enter")
        page.wait_for_function("window.__protoTagsSaved && window.__protoTagsSaved.length === 4", timeout=5000)
        page.wait_for_timeout(200)
        note_xy = page.evaluate("""() => {
          const el = [...document.querySelectorAll('.proto-note')].pop();
          return { left: parseFloat(el.style.left), top: parseFloat(el.style.top) };
        }""")
        assert abs(note_xy["left"] - 60.0) < 1.0 and abs(note_xy["top"] - 50.0) < 1.0, f"右键新增说明应落在点击位置：{note_xy}"
        assert page.eval_on_selector_all(".proto-note", "els => els.length") == 3

        # 顶部「添加标签」进入点选模式：在预览里点元素后弹窗，标签自动吸附并绑定该元素
        page.click("#protoAddTag")
        page.wait_for_timeout(150)
        assert page.eval_on_selector("#protoAddTag", "el => el.classList.contains('is-picking')"), "点选标签时按钮应处于点选态"
        page.frame_locator("#protoFrame").locator(".hero").click()
        page.wait_for_selector("#protoTagText", timeout=5000)
        page.fill("#protoTagText", "订单列表支持下拉刷新与分页")
        page.click("#protoTagOk")
        page.wait_for_function("window.__protoTagsSaved && window.__protoTagsSaved.length === 5", timeout=5000)
        page.wait_for_timeout(200)
        assert page.eval_on_selector_all(".proto-pin", "els => els.length") == 2, "新增后应有两枚标签钉"
        picked_tag = page.evaluate("window.__protoTagsSaved[4]")
        assert picked_tag.get("anchorLabel") or picked_tag.get("anchorSelector"), f"点选新增的标签应绑定元素: {picked_tag}"

        # 拖动标签钉：自动吸附到最近元素并高亮，松手后保存吸附后的坐标与绑定信息
        drag_pin = page.evaluate("""() => {
          const pin = [...document.querySelectorAll('.proto-pin')].pop();
          const dot = pin.querySelector('.proto-pin-dot');
          const r = dot.getBoundingClientRect();
          const frame = document.getElementById('protoFrame').getBoundingClientRect();
          return {
            id: pin.dataset.id,
            cx: r.left + r.width / 2,
            cy: r.top + r.height / 2,
            tx: frame.left + frame.width * 0.5,
            ty: frame.top + frame.height * 0.72,
            x: parseFloat(pin.style.left),
            y: parseFloat(pin.style.top),
          };
        }""")
        page.mouse.move(drag_pin["cx"], drag_pin["cy"])
        page.mouse.down()
        page.mouse.move(drag_pin["tx"], drag_pin["ty"], steps=8)
        page.wait_for_timeout(180)
        hl_display = page.frame_locator("#protoFrame").locator("[data-forge-anchor-hl]").evaluate("el => el.style.display")
        assert hl_display == "block", f"拖动标签时应在预览里高亮吸附元素，实际 {hl_display}"
        page.mouse.up()
        page.wait_for_function(
            f"window.__protoTagsSaved && (() => {{ const t = window.__protoTagsSaved.find((x) => x.id === '{drag_pin['id']}'); return t && t.anchorLabel && (Math.abs(parseFloat(t.x) * 100 - {drag_pin['x']}) > 1 || Math.abs(parseFloat(t.y) * 100 - {drag_pin['y']}) > 1); }})()",
            timeout=5000,
        )
        dragged_tag = page.evaluate(f"window.__protoTagsSaved.find((x) => x.id === '{drag_pin['id']}')")
        assert dragged_tag.get("anchorLabel"), f"拖动后应保留元素绑定: {dragged_tag}"

        # iframe 内元素上右键：可选「添加标签 / 添加说明」
        page.frame_locator("#protoFrame").locator(".card").first.click(button="right")
        page.wait_for_selector(".proto-ctx-menu", timeout=5000)
        el_menu = page.eval_on_selector_all(".proto-ctx-menu .ctx-item", "els => els.map((e) => e.textContent.trim())")
        assert el_menu == ["添加标签", "添加说明"], f"元素上右键应可选标签与说明，实际 {el_menu}"
        page.keyboard.press("Escape")
        page.wait_for_timeout(150)

        # 说明右键菜单：修改 / 删除；修改后原地变输入框，Enter 保存回只读文本框（无蒙版）
        page.locator(".proto-note").first.click(button="right")
        page.wait_for_selector(".proto-ctx-menu", timeout=5000)
        note_menu = page.eval_on_selector_all(".proto-ctx-menu .ctx-item", "els => els.map((e) => e.textContent.trim())")
        assert note_menu == ["修改", "删除"], f"说明右键菜单应为 修改/删除，实际 {note_menu}"
        page.locator(".proto-ctx-menu .ctx-item").nth(0).click()
        page.wait_for_selector(".proto-note.is-editing .proto-note-input", timeout=5000)
        assert page.evaluate("!document.querySelector('.proto-tag-mask')"), "修改已有说明不需要蒙版"
        page.fill(".proto-note.is-editing .proto-note-input", "修改后的说明文本")
        page.keyboard.press("Enter")
        page.wait_for_function(
            "window.__protoTagsSaved && window.__protoTagsSaved.some((t) => t.text === '修改后的说明文本')",
            timeout=5000,
        )
        page.wait_for_timeout(200)
        assert page.evaluate("document.querySelectorAll('.proto-note textarea').length") == 0, "保存后应回到只读文本框"
        assert "修改后的说明文本" in page.eval_on_selector(".proto-note", "el => el.textContent")

        # 标签右键菜单：修改标签 / 删除标签；修改走弹窗
        page.locator(".proto-pin").first.click(button="right")
        page.wait_for_selector(".proto-ctx-menu", timeout=5000)
        pin_menu = page.eval_on_selector_all(".proto-ctx-menu .ctx-item", "els => els.map((e) => e.textContent.trim())")
        assert pin_menu == ["修改标签", "转为说明", "删除标签"], f"标签右键菜单应为 修改标签/转为说明/删除标签，实际 {pin_menu}"
        page.locator(".proto-ctx-menu .ctx-item").nth(0).click()
        page.wait_for_selector("#protoTagText", timeout=5000)
        assert page.eval_on_selector("#protoTagText", "el => el.value") == "点击提交后校验手机号并跳转到订单详情页"
        page.fill("#protoTagText", "点击提交后校验手机号，成功跳订单详情")
        page.click("#protoTagOk")
        page.wait_for_function(
            "window.__protoTagsSaved && window.__protoTagsSaved.some((t) => t.text === '点击提交后校验手机号，成功跳订单详情')",
            timeout=5000,
        )

        # 拖动说明文本框：位置落盘，且不会变成输入框
        before_drag = page.evaluate("""() => {
          const t = window.__protoTagsSaved.find((x) => x.kind === 'note');
          const el = document.querySelector(`.proto-note[data-id="${t.id}"]`);
          const r = el.getBoundingClientRect();
          return { id: t.id, x: t.x, cx: r.left + r.width / 2, cy: r.top + r.height / 2 };
        }""")
        page.mouse.move(before_drag["cx"], before_drag["cy"])
        page.mouse.down()
        page.mouse.move(before_drag["cx"] + 90, before_drag["cy"] + 50, steps=8)
        page.mouse.up()
        page.wait_for_function(
            f"window.__protoTagsSaved && Math.abs((window.__protoTagsSaved.find((t) => t.id === '{before_drag['id']}') || {{}}).x - {before_drag['x']}) > 0.01",
            timeout=5000,
        )
        page.wait_for_timeout(200)
        assert page.evaluate("document.querySelectorAll('.proto-note textarea').length") == 0, "拖动后说明仍应是文本框"

        # 删除二次确认（说明）：取消保留，确认删除
        page.locator(".proto-note").first.click(button="right")
        page.wait_for_selector(".proto-ctx-menu", timeout=5000)
        page.locator(".proto-ctx-menu .ctx-item").nth(1).click()
        page.wait_for_selector("#cfCancel", timeout=5000)
        cancel_focus = page.evaluate("document.activeElement && document.activeElement.id")
        assert cancel_focus == "cfCancel", f"删除确认默认焦点应在「取消」，实际 {cancel_focus}"
        page.click("#cfCancel")
        page.wait_for_timeout(200)
        assert page.eval_on_selector_all(".proto-note", "els => els.length") == 3, "取消删除不应移除说明"
        page.locator(".proto-note").first.click(button="right")
        page.wait_for_selector(".proto-ctx-menu", timeout=5000)
        page.locator(".proto-ctx-menu .ctx-item").nth(1).click()
        page.wait_for_selector("#cfOk", timeout=5000)
        page.click("#cfOk")
        page.wait_for_function("window.__protoTagsSaved && window.__protoTagsSaved.length === 4", timeout=5000)
        page.wait_for_timeout(200)
        assert page.eval_on_selector_all(".proto-note", "els => els.length") == 2, "确认后应删掉一条说明"

        # 删除二次确认（标签）：右键菜单 删除标签（第 3 项，前面是修改标签 / 转为说明）
        pins_before = page.eval_on_selector_all(".proto-pin", "els => els.length")
        page.locator(".proto-pin").first.click(button="right")
        page.wait_for_selector(".proto-ctx-menu", timeout=5000)
        page.locator(".proto-ctx-menu .ctx-item").nth(2).click()
        page.wait_for_selector("#cfOk", timeout=5000)
        page.click("#cfOk")
        page.wait_for_function("window.__protoTagsSaved && window.__protoTagsSaved.length === 3", timeout=5000)
        page.wait_for_timeout(200)
        assert page.eval_on_selector_all(".proto-pin", "els => els.length") == pins_before - 1, "确认后应删掉一枚标签钉"

        # 历史版本下隐藏标签 / 说明（属于当前版本），切回恢复
        page.select_option("#protoVersion", "20261210-164600-000")
        page.wait_for_timeout(500)
        hidden = page.evaluate("document.getElementById('protoTagsLayer') ? document.getElementById('protoTagsLayer').hidden : true")
        assert hidden, "预览历史版本时应隐藏标签与说明"
        page.select_option("#protoVersion", "")
        page.wait_for_timeout(300)
        assert page.eval_on_selector_all(".proto-pin", "els => els.length") == 1, "切回当前版本应恢复标签钉"
        assert page.eval_on_selector_all(".proto-note", "els => els.length") == 2, "切回当前版本应恢复说明文本框"
        shot(page, "05c-原型页-标签说明完成")

        # 原型历史版本：切到旧版后出现「恢复此版本」，再切回当前
        page.select_option("#protoVersion", "20261210-164600-000")
        page.wait_for_timeout(600)
        restore_visible = page.eval_on_selector("#protoRestore", "el => !el.hidden")
        assert restore_visible, "切到历史版本后应出现恢复按钮"
        shot(page, "15-原型页-历史版本")
        page.select_option("#protoVersion", "")
        page.wait_for_timeout(300)

        # 原型问答输入框：和主对话框一样高（默认 76px，不是单行 input）
        edit_h = page.eval_on_selector("#protoEditInput", "el => Math.round(el.getBoundingClientRect().height)")
        assert edit_h >= 70, f"原型问答输入框应与对话框同高（>=70px），实际 {edit_h}"

        # 原型修改过程浮窗：落在预览框内左侧，不占文档流，思考内容自动贴底
        page.evaluate("window.__protoEditDelay = 4000")
        reads_before = page.evaluate("window.__htmlReads || 0")
        page.fill("#protoEditInput", "增加更多页面")
        page.click("#protoEditDo")
        page.wait_for_selector("#protoProgressOverlay", timeout=5000)
        page.wait_for_timeout(200)
        geom = page.evaluate("""() => {
          const stage = document.querySelector('.proto-stage').getBoundingClientRect();
          const overlay = document.getElementById('protoProgressOverlay').getBoundingClientRect();
          const frame = document.getElementById('protoFrame').getBoundingClientRect();
          return {
            insideLeft: overlay.left >= stage.left && overlay.left < frame.left + frame.width / 2,
            insideVertical: overlay.top >= stage.top - 1 && overlay.bottom <= stage.bottom + 1,
            frameUnchanged: Math.round(frame.height) === Math.round(stage.height - 32),
            stick: (() => {
              const el = document.getElementById('protoProgThink');
              return el.scrollHeight <= el.clientHeight || el.scrollTop + el.clientHeight >= el.scrollHeight - 2;
            })(),
            outerStick: (() => {
              const el = document.querySelector('#protoProgressOverlay .pi-progress');
              return !el || el.scrollHeight <= el.clientHeight || el.scrollTop + el.clientHeight >= el.scrollHeight - 2;
            })(),
          };
        }""")
        assert geom["insideLeft"] and geom["insideVertical"] and geom["frameUnchanged"], geom
        assert geom["stick"] and geom["outerStick"], f"思考内容应自动贴底: {geom}"
        shot(page, "22-原型页-修改过程浮窗")

        # 过程浮窗可以往左收成窄条，再点开恢复
        page.click("#protoOverlayToggle")
        page.wait_for_timeout(150)
        folded = page.evaluate("""() => {
          const ov = document.getElementById('protoProgressOverlay');
          return {
            collapsed: ov?.classList.contains('is-collapsed') === true,
            width: Math.round(ov?.getBoundingClientRect().width || 0),
            rail: !!document.querySelector('.ppo-rail'),
          };
        }""")
        assert folded["collapsed"] and folded["width"] <= 52 and folded["rail"], folded
        shot(page, "22b-原型页-思考过程收起")
        page.click(".ppo-rail")
        page.wait_for_timeout(150)
        assert page.eval_on_selector(
            "#protoProgressOverlay", "el => !el.classList.contains('is-collapsed')"
        ), "点窄条应能重新展开思考过程"

        # 生成过程中边写边刷预览：任务还没结束，iframe 内容也应被重新读取刷新
        page.wait_for_timeout(800)
        live = page.evaluate("({ resolved: window.__protoEditResolved === true, reads: window.__htmlReads || 0 })")
        assert not live["resolved"], f"此处应仍在生成中: {live}"
        assert live["reads"] > reads_before, f"写文件后应主动刷新预览，读文件次数 {live}"

        page.wait_for_function(
            "() => !document.getElementById('protoProgressOverlay') && (window.__lastProtoEdit || '').includes('增加更多页面')",
            timeout=5000,
        )
        page.evaluate("window.__protoEditDelay = 280")
        # 线索目录：修改完成后在原型左侧像目录一样列出，Markdown 渲染并高亮关键约束
        page.wait_for_selector("#protoClues .pc-item", timeout=5000)
        clue_text = page.eval_on_selector_all(
            "#protoClues .pc-text", "els => els.map((el) => el.textContent).join('\\n')"
        )
        assert "三列" in clue_text, clue_text
        marks = page.eval_on_selector_all("#protoClues mark.md-hl", "els => els.length")
        assert marks >= 1, "线索里的 ==高亮== 应渲染成 mark"
        code_chips = page.eval_on_selector_all("#protoClues .pc-text code", "els => els.length")
        assert code_chips >= 1, "线索里的行内代码应渲染成 code"
        side_geom = page.evaluate("""() => {
          const side = document.querySelector('.proto-sidebar').getBoundingClientRect();
          const frame = document.getElementById('protoFrame').getBoundingClientRect();
          return {
            sidebarVisible: side.width >= 200,
            frameRight: frame.left >= side.right,
            frameWide: frame.width > side.width,
          };
        }""")
        assert side_geom["sidebarVisible"] and side_geom["frameRight"], side_geom
        assert side_geom["frameWide"], "原型区域应在右侧并有足够宽度"
        shot(page, "23-原型页-线索目录")
        frame_before = page.eval_on_selector("#protoFrame", "el => el.getBoundingClientRect().width")
        page.click("#protoCluesToggle")
        page.wait_for_timeout(260)
        collapsed = page.evaluate("""() => {
          const side = document.querySelector('.proto-sidebar');
          const rect = side.getBoundingClientRect();
          const frame = document.getElementById('protoFrame').getBoundingClientRect();
          return {
            collapsed: side.classList.contains('is-collapsed'),
            narrow: rect.width <= 48,
            frameWider: frame.width > 0,
          };
        }""")
        assert collapsed["collapsed"] and collapsed["narrow"], collapsed
        frame_after = page.eval_on_selector("#protoFrame", "el => el.getBoundingClientRect().width")
        assert frame_after > frame_before, "收起线索后原型区域应自动变宽"
        shot(page, "23b-原型页-线索目录收起")
        page.click("#protoCluesToggle")
        page.wait_for_timeout(260)

        # 首版骨架：重启后按落盘进度还原，失败页不能被误标成已完成
        page.evaluate("""() => {
          window.__protoClues = [
            { id: 's0', createdAt: '2026-12-13 20:00', source: '新建项目时的原型骨架描述',
              text: '做一个宠物服务预约小程序', page: '', applied: true, status: 'done' },
            { id: 's1', createdAt: '2026-12-13 20:00', source: '新建项目时的页面规划',
              text: '首页 · 服务列表', page: '首页', applied: true, status: 'done' },
            { id: 's2', createdAt: '2026-12-13 20:00', source: '新建项目时的页面规划',
              text: '预约 · 下单', page: '预约', applied: true, status: 'done' },
          ];
          window.__protoSkeleton = {
            brief: '做一个宠物服务预约小程序',
            status: 'failed',
            tasks: [
              { title: '首页', page: '首页', blocks: ['服务列表'], status: 'done', fallback: false },
              { title: '预约', page: '预约', blocks: ['下单'], status: 'failed', fallback: false },
            ],
          };
        }""")
        page.click('.tab[data-tab="chat"]')
        page.wait_for_timeout(200)
        page.click('.tab[data-tab="proto"]')
        page.wait_for_timeout(900)
        skel = page.evaluate("""() => {
          const group = document.querySelector('.pc-skel-group');
          return {
            group: !!group,
            children: group ? group.querySelectorAll('.pc-sub-item').length : 0,
            text: group?.textContent || '',
            retry: !!group?.querySelector('.pc-retry'),
          };
        }""")
        assert skel["group"], skel
        assert skel["children"] == 2, skel
        assert "生成失败" in skel["text"] and "失败" in skel["text"], skel
        assert "1 父线索 · 2 子线索已完成" not in skel["text"], f"失败页不能被标成已完成: {skel}"
        assert skel["retry"], "失败线索右侧应有重试按钮"
        shot(page, "23c-原型页-首版骨架失败状态")

        # 点「重试」：从失败页继续，进度落盘后恢复成已完成；生成时预览应切到当前生成页
        page.evaluate("""() => {
          window.__protoPagedHtml = `<!doctype html><html><head><meta charset="utf-8"><style>
            body{margin:0;font:14px -apple-system,"PingFang SC",sans-serif;background:#eef1f6}
            .bar{display:flex;gap:8px;padding:8px;background:#fff;border-bottom:1px solid #e5e7eb}
            .bar button{padding:6px 12px;border:1px solid #d1d5db;border-radius:8px;background:#fff}
            .bar button.on{background:#2563eb;color:#fff}
            .frame{display:none;max-width:340px;margin:16px auto;background:#fff;border-radius:16px;padding:16px;min-height:520px}
            .frame.on{display:block}
            .card{border:1px solid #e5e7eb;border-radius:10px;padding:12px;margin:10px 0}
          </style></head><body>
            <div class="bar" data-forge-chrome="1">
              <button data-p="0">首页</button><button data-p="1">商品列表</button>
              <button data-p="2">商品详情</button><button data-p="3">预约</button>
            </div>
            <div class="frame on" data-page="首页"><h2>首页</h2><div class="card">首页卡片</div></div>
            <div class="frame" data-page="商品列表"><h2>商品列表</h2><div class="card">商品项 1</div></div>
            <div class="frame" data-page="商品详情"><h2>商品详情</h2><div class="card">详情卡片</div></div>
            <div class="frame" data-page="预约"><h2>预约</h2><div class="card">预约表单</div></div>
            <script>
              var tabs=document.querySelectorAll('.bar button'), frames=document.querySelectorAll('.frame');
              tabs.forEach(function(t){t.onclick=function(){var i=Number(t.getAttribute('data-p'));tabs.forEach(function(x){x.classList.toggle('on',x===t);});frames.forEach(function(f,idx){f.classList.toggle('on',idx===i);});};});
            </script>
          </body></html>`;
        }""")
        page.click(".pc-skel-group .pc-retry")
        page.wait_for_function(
            "() => window.__protoSkeleton?.status === 'done'", timeout=6000
        )
        page.wait_for_function(
            "() => (document.querySelector('.pc-skel-group')?.textContent || '').includes('2 子线索已完成')",
            timeout=4000,
        )
        retried = page.evaluate("""() => ({
          status: window.__protoSkeleton?.status,
          tasks: (window.__protoSkeleton?.tasks || []).map((t) => t.status).join(','),
        })""")
        assert retried["status"] == "done" and retried["tasks"] == "done,done", retried
        page.frame_locator("#protoFrame").locator('.frame.on[data-page="预约"]').wait_for(timeout=5000)
        shot(page, "23d-原型页-首版骨架重试完成")

        # 标签 / 说明跟着页面走：不同页面只显示自己的标签与说明
        page.evaluate("""() => {
          window.__protoTags = [
            { id: 'p-home', kind: 'pin', text: '首页专属标签', x: 0.25, y: 0.2, page: '首页', anchorSelector: '.card', anchorLabel: '首页卡片' },
            { id: 'n-home', kind: 'note', text: '首页说明：展示推荐卡片', x: 0.5, y: 0.5, page: '首页' },
            { id: 'p-list', kind: 'pin', text: '列表专属标签', x: 0.25, y: 0.2, page: '商品列表', anchorSelector: '.card', anchorLabel: '商品项 1' },
          ];
        }""")
        page.click('.tab[data-tab="chat"]')
        page.wait_for_timeout(200)
        page.click('.tab[data-tab="proto"]')
        page.wait_for_timeout(800)
        page.frame_locator("#protoFrame").locator('.bar [data-p="0"]').click()
        page.wait_for_function(
            "() => { const pins = [...document.querySelectorAll('.proto-pin')]; return pins.length === 1 && pins[0].textContent.includes('首页专属标签'); }",
            timeout=5000,
        )
        assert page.eval_on_selector_all(".proto-note", "els => els.length") == 1, "首页应显示自己的说明"
        page.frame_locator("#protoFrame").locator('.bar [data-p="1"]').click()
        page.wait_for_function(
            "() => { const pins = [...document.querySelectorAll('.proto-pin')]; return pins.length === 1 && pins[0].textContent.includes('列表专属标签'); }",
            timeout=5000,
        )
        assert page.eval_on_selector_all(".proto-note", "els => els.length") == 0, "商品列表不应显示首页的说明"
        # 在商品列表点选元素新增标签：记录所属页面并绑定当前页元素
        page.click("#protoAddTag")
        page.wait_for_timeout(150)
        page.frame_locator("#protoFrame").locator('.frame.on .card').click()
        page.wait_for_selector("#protoTagText", timeout=5000)
        page.fill("#protoTagText", "列表卡片点击进入详情")
        page.click("#protoTagOk")
        page.wait_for_function(
            "window.__protoTagsSaved && window.__protoTagsSaved.some((t) => t.text === '列表卡片点击进入详情' && t.page === '商品列表')",
            timeout=5000,
        )
        page.wait_for_timeout(200)
        assert page.eval_on_selector_all(".proto-pin", "els => els.length") == 2, "商品列表应显示自己的两枚标签"
        list_tag = page.evaluate("window.__protoTagsSaved.find((t) => t.text === '列表卡片点击进入详情')")
        assert "商品项" in (list_tag.get("anchorLabel") or ""), f"标签应绑定到列表卡片元素: {list_tag}"
        page.frame_locator("#protoFrame").locator('.bar [data-p="0"]').click()
        page.wait_for_function(
            "() => { const pins = [...document.querySelectorAll('.proto-pin')]; return pins.length === 1 && pins[0].textContent.includes('首页专属标签'); }",
            timeout=5000,
        )
        page.evaluate("window.__protoPagedHtml = null")

        # 首版骨架可收起 / 展开：点分组标题或「收起小任务」按钮都能生效
        page.click(".pc-skel-group > .pc-group-head")
        page.wait_for_timeout(150)
        assert page.eval_on_selector_all(".pc-skel-group .pc-sub-item", "els => els.length") == 0, "点首版骨架标题应收起子任务"
        page.click(".pc-skel-group > .pc-group-head")
        page.wait_for_timeout(150)
        assert page.eval_on_selector_all(".pc-skel-group .pc-sub-item", "els => els.length") == 2, "再点应展开子任务"
        page.click(".pc-skel-group .pc-skel-toggle")
        page.wait_for_timeout(150)
        assert page.eval_on_selector_all(".pc-skel-group .pc-sub-item", "els => els.length") == 0, "点「收起小任务」也应能收起"
        page.click(".pc-skel-group .pc-skel-toggle")
        page.wait_for_timeout(150)
        assert page.eval_on_selector_all(".pc-skel-group .pc-sub-item", "els => els.length") == 2, "点「展开小任务」应恢复"

        # 修改队列：第一条显示「实现中」并转圈，第二条显示「队列中」；
        # 每条要求左侧拆成「1 父线索 + n 子线索」
        page.evaluate("window.__protoEditDelay = 1200")
        page.fill("#protoEditInput", "加搜索框；主色换成橙色")
        page.click("#protoEditDo")
        page.wait_for_selector(".pc-item-running", timeout=3000)
        page.fill("#protoEditInput", "列表支持分页。补充空状态")
        page.click("#protoEditDo")
        page.wait_for_selector(".pc-item-queued", timeout=3000)
        page.wait_for_function(
            "() => document.querySelectorAll('.pc-queue-group .pc-sub-item').length >= 2",
            timeout=3000,
        )
        queue_state = page.evaluate("""() => {
          const running = document.querySelector('.pc-item-running');
          const queued = document.querySelector('.pc-item-queued');
          return {
            runningText: running?.textContent || "",
            queuedText: queued?.textContent || "",
            spinning: !!running?.querySelector('.spinner'),
          };
        }""")
        assert "实现中" in queue_state["runningText"], queue_state
        assert "队列中" in queue_state["queuedText"], queue_state
        assert queue_state["spinning"], "实现中的线索应显示转圈"
        queue_text = page.eval_on_selector(".pc-queue-group", "el => el.textContent")
        assert "1 父线索 · 2 子线索" in queue_text, queue_text
        shot(page, "24-原型页-线索状态与队列")
        # 线索项里序号 / 对勾和正文在同一行（不是序号单独占一行）
        align = page.evaluate("""() => {
          const item = document.querySelector('.pc-queue-group .pc-sub-item');
          const idx = item?.querySelector('.pc-idx')?.getBoundingClientRect();
          const txt = item?.querySelector('.pc-text')?.getBoundingClientRect();
          return {
            display: item ? getComputedStyle(item).display : '',
            sameRow: !!(idx && txt && Math.abs(idx.top - txt.top) < 10 && idx.left < txt.left),
          };
        }""")
        assert align["display"] == "grid" and align["sameRow"], align
        page.wait_for_function(
            "() => !document.querySelector('.pc-item-running') && !document.querySelector('.pc-item-queued') && !document.querySelector('.pc-queue-group')",
            timeout=8000,
        )
        done_badges = page.eval_on_selector_all("#protoClues .pc-badge.done", "els => els.length")
        assert done_badges >= 1, "完成后的线索应显示「已完成」"
        assert page.eval_on_selector_all(".pc-queue-group", "els => els.length") == 0, "成功后本次修改应归档成线索，不再保留临时队列"
        archived = page.eval_on_selector_all(
            "#protoClues .pc-tree > details .pc-text", "els => els.map((el) => el.textContent.trim())"
        )
        assert len(archived) >= 2, archived
        assert "三列" in archived[0], f"最新线索应排在最上面: {archived}"
        assert "旧线索" in archived[-1], f"旧线索应排在后面: {archived}"
        shot(page, "24b-原型页-修改归档线索倒序")

        # 原型对话框粘贴截图：缩略图 + 图片路径随指令交给 Claude
        page.evaluate("""() => {
          const b64 = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAusB9Wl2n0kAAAAASUVORK5CYII=";
          const bin = atob(b64);
          const arr = new Uint8Array(bin.length);
          for (let i = 0; i < bin.length; i++) arr[i] = bin.charCodeAt(i);
          const file = new File([arr], "shot.png", { type: "image/png" });
          const dt = new DataTransfer();
          dt.items.add(file);
          const input = document.getElementById("protoEditInput");
          input.dispatchEvent(new ClipboardEvent("paste", {
            clipboardData: dt, bubbles: true, cancelable: true,
          }));
        }""")
        page.wait_for_selector("#protoPasteStrip img", timeout=5000)
        shot(page, "24c-原型页-粘贴截图")
        page.fill("#protoEditInput", "按截图调整卡片")
        page.click("#protoEditDo")
        page.wait_for_function(
            "() => (window.__lastProtoEdit || '').includes('paste-stub.png')", timeout=5000
        )
        page.wait_for_function(
            "() => !document.querySelector('.pc-item-running') && document.getElementById('protoPasteStrip')?.hidden === true",
            timeout=6000,
        )
        proto_prompt = page.evaluate("window.__lastProtoEdit")
        assert "按截图调整卡片" in proto_prompt and "【截图附件】" in proto_prompt, proto_prompt
        page.evaluate("window.__protoEditDelay = 280")

        # 对话：思考与正文都按码字机输出，流式过程中必须始终贴底，结束后自动收起思考
        page.click('.tab[data-tab="chat"]')
        page.wait_for_timeout(300)
        page.fill("#promptInput", "把首页标题换成深色卡片风格")
        page.click("#sendBtn")
        page.wait_for_timeout(350)
        mid = page.evaluate("""() => {
          const box = document.getElementById('messages');
          const think = document.querySelector('.msg:not(.user) .think-body');
          const bubble = document.querySelector('.msg:not(.user) .bubble');
          return {
            atBottom: box.scrollHeight - box.scrollTop - box.clientHeight < 4,
            thinkAtBottom: !think || think.scrollHeight <= think.clientHeight
              || think.scrollTop + think.clientHeight >= think.scrollHeight - 2,
            thinking: (think?.textContent || '').length,
            text: (bubble?.textContent || '').length,
            busy: document.getElementById('sendBtn')?.classList.contains('is-stop') === true,
          };
        }""")
        print(f"  · 流式中: 贴底={mid['atBottom']} 思考字数={mid['thinking']} 正文字数={mid['text']} 忙碌={mid['busy']}")
        shot(page, "10-对话-思考码字机")
        page.wait_for_function("""() => {
          const think = document.querySelector('.msg:not(.user) .think');
          const bubble = document.querySelector('.msg:not(.user) .bubble');
          const box = document.getElementById('messages');
          return think && !think.classList.contains('open')
            && bubble && bubble.textContent.includes('已经改好了')
            && !document.getElementById('sendBtn')?.classList.contains('is-stop')
            && box.scrollHeight - box.scrollTop - box.clientHeight < 4;
        }""", timeout=15000)
        page.wait_for_timeout(200)
        shot(page, "11-对话-完成自动收起并贴底")
        assert mid["atBottom"] and mid["thinkAtBottom"] and mid["thinking"] > 0 and mid["busy"], mid

        # 消息时间 + 右侧提问记录按日期分组（默认展开，可收起）
        date_label = page.eval_on_selector(".ai-date-head .ai-date-label", "el => el.textContent")
        ask_time = page.eval_on_selector(".ai-item .ai-time", "el => el.textContent")
        msg_time = page.eval_on_selector(".msg .msg-time", "el => el.textContent")
        assert len(date_label) == 10 and date_label[4] == "-", date_label
        assert ":" in ask_time, ask_time
        assert ":" in msg_time, msg_time
        page.click(".ai-date-head")
        page.wait_for_timeout(120)
        collapsed = page.eval_on_selector(".ai-date", "el => el.classList.contains('closed')")
        assert collapsed, "点日期标题应能收起该日期"
        page.click(".ai-date-head")
        page.wait_for_timeout(120)
        print(f"  · 提问记录: 日期={date_label} 条目时间={ask_time} 消息时间={msg_time} 可收起={collapsed}")
        shot(page, "18-提问记录按日期分组")

        # 粘贴截图：缩略图挂到输入框上方，只发图也能发送，路径会进提示词
        page.evaluate("""() => {
          const b64 = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAusB9Wl2n0kAAAAASUVORK5CYII=";
          const bin = atob(b64);
          const arr = new Uint8Array(bin.length);
          for (let i = 0; i < bin.length; i++) arr[i] = bin.charCodeAt(i);
          const file = new File([arr], "shot.png", { type: "image/png" });
          const dt = new DataTransfer();
          dt.items.add(file);
          const input = document.getElementById("promptInput");
          input.dispatchEvent(new ClipboardEvent("paste", {
            clipboardData: dt, bubbles: true, cancelable: true,
          }));
        }""")
        page.wait_for_selector("#pasteStrip img", timeout=5000)
        shot(page, "13-对话-粘贴截图")
        page.click("#sendBtn")
        page.wait_for_function("""() => {
          const imgs = document.querySelectorAll('.msg.user .msg-img');
          return imgs.length === 1 && !document.getElementById('sendBtn')?.classList.contains('is-stop');
        }""", timeout=15000)
        prompt = page.evaluate("window.__lastChatPrompt")
        assert ".forge/paste/paste-stub.png" in prompt, prompt
        print(f"  · 粘贴截图: 缩略图已挂载，提示词含路径")
        shot(page, "14-对话-截图消息")

        # UI 设计页：点一键复刻，停在写入过程中看码字机
        page.click('.tab[data-tab="ui"]')
        page.wait_for_timeout(700)
        shot(page, "06-UI页-分析")

        # UI 复刻结果页的验收审查：按钮在顶栏与当前页舞台，传当前页索引给 Rust 读取设计稿
        assert page.eval_on_selector("#uiReviewBtn", "el => !!el"), "UI 结果页顶栏应有「验收审查」按钮"
        page.click("#uiReviewBtn")
        page.wait_for_selector(".dr-modal .dr-summary", timeout=4000)
        ui_review_args = page.evaluate("window.__reviewCalls[window.__reviewCalls.length - 1]")
        assert ui_review_args["scope"] == "ui" and ui_review_args["pageIndex"] == 0, ui_review_args
        assert "验收审查 ·" in page.inner_text(".dr-modal .modal-head"), "弹窗标题应标明当前页"
        page.click("#drClose")
        page.wait_for_function("() => !document.querySelector('.dr-modal')", timeout=3000)

        # 页面画廊：4 页卡片、第一页有预览图（data URL）、点第二页进入无图兜底
        page.wait_for_selector(".ui-gcard", timeout=5000)
        assert page.eval_on_selector_all(".ui-gcard", "els => els.length") == 4, "应画出 4 张页面卡片"
        assert page.eval_on_selector('.ui-gcard[data-index="1"] .ui-state-tag', "el => el.textContent") == "初始状态", "多状态页面应在卡片显示状态"
        page.wait_for_selector('.ui-gcard[data-index="0"] .ui-gthumb img', timeout=5000)
        page.evaluate("document.querySelector('.ui-gallery').dataset.pageSwitchMark = 'keep'")
        page.click('.ui-gcard[data-index="1"]')
        page.wait_for_timeout(200)
        assert page.eval_on_selector(".ui-stage-img .ui-stage-ph", "el => !!el"), "无图页面应显示上传兜底"
        attach = page.eval_on_selector(".ui-composer-attach", "el => el.textContent")
        assert "分类" in attach, attach

        # 右侧页面 tab：和原型预览一样点页名就地切换，不重建左侧画廊 / 整个 UI 页
        tabs = page.eval_on_selector_all(".ui-page-tab", "els => els.map((e) => e.textContent.trim())")
        assert tabs == ["首页", "分类", "详情页", "我的"], tabs
        assert page.eval_on_selector(".ui-page-tab.active", "el => el.textContent.trim()") == "分类"
        assert page.eval_on_selector(".ui-stage-head b", "el => el.textContent") == "分类"
        assert page.eval_on_selector(".ui-stage-head .ui-state-tag", "el => el.textContent") == "初始状态", "标题栏应显示当前页面状态"
        page.click('[data-page-tab="0"]')
        page.wait_for_timeout(200)
        assert page.eval_on_selector(".ui-gallery", "el => el.dataset.pageSwitchMark") == "keep", "切页不应重建整个 UI 页"
        assert page.eval_on_selector(".ui-stage-head b", "el => el.textContent") == "首页"
        assert page.eval_on_selector('.ui-gcard[data-index="0"]', "el => el.classList.contains('active')")

        # 布局：左栏占约三分之一（画廊 + 输入框 + 本次改动），右边预览更大
        layout = page.evaluate("""() => {
          const body = document.querySelector('.ui-work-body').getBoundingClientRect();
          const left = document.querySelector('.ui-left-pane').getBoundingClientRect();
          const right = document.querySelector('.ui-right-pane').getBoundingClientRect();
          return {
            ratio: left.width / body.width,
            rightWider: right.width > left.width,
            composerLeft: !!document.getElementById('uiPageInput')?.closest('.ui-left-pane'),
            dockLeft: !!document.querySelector('.ui-code-dock')?.closest('.ui-left-pane'),
          };
        }""")
        assert 0.28 <= layout["ratio"] <= 0.38, layout
        assert layout["rightWider"] and layout["composerLeft"] and layout["dockLeft"], layout
        print(f"  · UI 布局: 左栏占比={layout['ratio']:.2f}")

        page.click('[data-page-tab="1"]')
        page.wait_for_timeout(200)
        assert page.eval_on_selector(".ui-stage-head b", "el => el.textContent") == "分类"
        # UI 指令框粘贴截图：缩略图 + 路径随指令交给 Claude
        page.evaluate("""() => {
          const b64 = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAusB9Wl2n0kAAAAASUVORK5CYII=";
          const bin = atob(b64);
          const arr = new Uint8Array(bin.length);
          for (let i = 0; i < bin.length; i++) arr[i] = bin.charCodeAt(i);
          const file = new File([arr], "shot.png", { type: "image/png" });
          const dt = new DataTransfer();
          dt.items.add(file);
          const input = document.getElementById("uiPageInput");
          input.dispatchEvent(new ClipboardEvent("paste", {
            clipboardData: dt, bubbles: true, cancelable: true,
          }));
        }""")
        page.wait_for_selector("#uiPasteStrip img", timeout=5000)
        assert not page.eval_on_selector("#uiPageModify", "el => el.disabled"), "只有截图时「修改」也应可用"
        shot(page, "19b-UI页-粘贴截图")
        page.fill("#uiPageInput", "把分类页改成两列")
        page.wait_for_timeout(120)
        assert not page.eval_on_selector("#uiPageModify", "el => el.disabled"), "输入指令后「修改」应可用"
        page.evaluate("window.__uiPageTaskDelay = 1200")
        page.click("#uiPageModify")
        # 单页修改进行中：左栏上半部分显示 Claude 进度，画廊先隐藏
        assert page.eval_on_selector_all(".ui-gallery", "els => els.length") == 0, "修改进行中应隐藏画廊"
        assert "正在修改" in page.eval_on_selector(".ui-analyze-top .pip-head", "el => el.textContent"), "左栏应显示当前修改进度"
        page.wait_for_function("() => window.__lastUiPageTask && window.__lastUiPageTask.mode === 'modify'", timeout=5000)
        task = page.evaluate("window.__lastUiPageTask")
        assert task["index"] == 1, task
        assert "两列" in task["instruction"], task
        assert "paste-stub.png" in task["instruction"] and "【截图附件】" in task["instruction"], task
        # 思考和回复都较长：进度面板内外滚动都应贴住最新一行
        page.wait_for_function("""() => {
          const think = document.getElementById('uiProgThink');
          const text = document.getElementById('uiProgText');
          return think && think.textContent.length > 300 && text && text.textContent.length > 200;
        }""", timeout=4000)
        page.wait_for_timeout(120)
        ui_stick = page.evaluate("""() => {
          const stick = (id) => {
            const el = document.getElementById(id);
            return !el || el.scrollHeight <= el.clientHeight
              || el.scrollTop + el.clientHeight >= el.scrollHeight - 2;
          };
          const top = document.querySelector('.ui-analyze-top');
          return {
            think: stick('uiProgThink'),
            text: stick('uiProgText'),
            outer: !top || top.scrollHeight <= top.clientHeight
              || top.scrollTop + top.clientHeight >= top.scrollHeight - 2,
          };
        }""")
        assert ui_stick["think"] and ui_stick["text"] and ui_stick["outer"], f"UI 进度面板应自动贴底: {ui_stick}"
        page.wait_for_function(
            """() => document.querySelector('.ui-gcard[data-index="1"] .ui-gstatus')?.textContent.includes('已修改')""",
            timeout=5000,
        )
        page.evaluate("window.__uiPageTaskDelay = 0")
        print(f"  · UI 单页修改: index={task['index']} mode={task['mode']} 状态已回写")
        shot(page, "19-UI页-单页修改")

        # 右上角分析报告弹窗：工作区不再常驻分析长文，点按钮才显示
        assert page.eval_on_selector_all("#uiAnalysisText", "els => els.length") == 0, "分析长文不应常驻工作区"
        page.click("#uiOpenReport")
        page.wait_for_selector("#uiReportText", timeout=5000)
        report = page.eval_on_selector("#uiReportText", "el => el.textContent")
        assert "页面结构" in report, report
        assert page.eval_on_selector_all("#uiReportText .md-h2", "els => els.length") >= 1, "分析报告应按 Markdown 渲染标题"
        assert page.eval_on_selector_all("#uiReportText mark.md-hl", "els => els.length") >= 1, "分析报告应高亮 ==关键结论=="
        shot(page, "21-UI页-分析报告弹窗")
        page.click("#urOk")
        page.wait_for_timeout(150)
        assert page.eval_on_selector_all("#uiReportText", "els => els.length") == 0, "弹窗关闭后不应残留"

        page.click("#uiReplicate")
        page.wait_for_timeout(1800)
        stop_ui = page.eval_on_selector('[data-stop-task="ui"]', "el => !!el")
        assert stop_ui, "UI 复刻进行中应出现「停止」按钮"
        shot(page, "07-UI页-码字机写入中")
        page.wait_for_timeout(1400)
        shot(page, "08-UI页-写入完成")
        dock_open = page.eval_on_selector(".ui-code-dock", "el => el.open")
        assert not dock_open, "复刻完成后「本次改动」应自动收起"
        print("  · 复刻完成后本次改动面板已自动收起")

        # 复刻完成后「查看页面」：VSCode 风格内嵌预览窗口
        page.wait_for_selector("#uiPreview", timeout=5000)
        page.click("#uiPreview")
        page.wait_for_selector("#pvOverlay", timeout=5000)
        page.wait_for_timeout(900)
        shot(page, "12-UI页-查看页面")
        page.click("#pvClose")
        page.wait_for_timeout(200)

        # 原型转 UI：点下就进入分析页，上半部分显示 Claude 分析、画廊隐藏；
        # 产物落盘后右侧实时渲染，全程不需要切 tab
        page.evaluate("window.__protoToUiDelay = 3000")
        page.click("#uiFromPrototype")
        page.wait_for_selector(".ui-analyze-top .pi-progress", timeout=2000)
        assert page.eval_on_selector_all(".ui-gallery", "els => els.length") == 0, "分析中应隐藏页面画廊"
        assert "分析" in page.eval_on_selector(".ui-analyze-top .pip-head", "el => el.textContent"), "左栏上半部分应显示 Claude 分析"
        assert page.eval_on_selector(".pb-badge", "el => el.textContent").strip().endswith("分析中"), "顶部状态应显示分析中"
        # 设计稿一落盘，右侧预览立刻换成设计稿（任务还在跑、不需要切 tab）
        page.wait_for_function(
            """() => {
              const f = document.querySelector('.ui-stage-frame');
              const src = f ? (f.getAttribute('src') || '') : '';
              return src.startsWith('data:text/html') && decodeURIComponent(src).includes('租赁首页');
            }""",
            timeout=2500,
        )
        assert page.eval_on_selector_all(".ui-analyze-top .pi-progress", "els => els.length") == 1, "设计稿应在任务结束前实时渲染"
        assert page.eval_on_selector_all(".ui-gallery", "els => els.length") == 0, "生成中画廊应保持隐藏，等全部完成再展示"
        shot(page, "20a-UI页-分析中实时产物")
        page.wait_for_selector(".ui-gallery", timeout=6000)
        assert page.eval_on_selector_all(".ui-gcard", "els => els.length") == 2, "原型转 UI 完成后应画出 2 个页面"
        assert "UI 设计稿已生成，点右上角" not in page.evaluate("() => document.body.innerText"), "旧的复刻提示文案应移除"
        assert page.eval_on_selector(".ui-kind-tag", "el => el.textContent").strip() == "原型"
        page.wait_for_selector(".ui-stage-frame", timeout=5000)
        frame_src = page.eval_on_selector(".ui-stage-frame", "el => el.src")
        assert frame_src.startswith("data:text/html"), frame_src
        assert "%3Csvg" in frame_src or "<svg" in frame_src, "首页应渲染重绘后的 UI 设计稿"
        # 当前页没有静态图，画廊缩略图用原型 iframe 实时渲染
        assert page.eval_on_selector_all('.ui-gthumb-live .ui-gframe', "els => els.length") == 2, "设计稿/原型缩略图应实时渲染"
        thumb_src = page.eval_on_selector('.ui-gthumb-live .ui-gframe', "el => el.src")
        assert thumb_src.startswith("data:text/html"), thumb_src
        assert "%3Csvg" in thumb_src or "<svg" in thumb_src, "UI 设计稿应带本地 SVG 切图"
        badge = page.eval_on_selector('.ui-gcard[data-index="0"] .ui-gthumb-tag', "el => el.textContent")
        assert badge == "UI", badge
        shot(page, "20-UI页-原型转UI")

        # 设计稿放大 + 牵引线：标题右侧按钮可开关，悬停元素展示具体 CSS
        page.wait_for_function(
            """() => {
              const f = document.querySelector('.ui-stage-frame');
              const src = f ? (f.getAttribute('src') || '') : '';
              return src.includes('forge-leader') && src.includes('fitDesign');
            }""",
            timeout=5000,
        )
        assert page.eval_on_selector_all("#uiLeaderToggle", "els => els.length") == 1, "设计图标题右侧应有牵引线按钮"
        fl = page.frame_locator(".ui-stage-frame")
        fit_state = fl.locator("body").evaluate("""el => {
          const w = el.ownerDocument.defaultView;
          const c = [...el.children].find((x) => !/^(SCRIPT|STYLE|LINK|META|P|H1|H2)$/i.test(x.tagName));
          return {
            zoom: parseFloat(el.style.zoom || '0'),
            shellH: c ? c.offsetHeight : 0,
            innerW: w.innerWidth, innerH: w.innerHeight,
          };
        }""")
        # 可用区域足够大时应放大；设计稿本身比可用区域高时 fitDesign 保持原尺寸不缩小
        if fit_state["zoom"] > 1.02:
            assert fit_state["zoom"] > 1.05, f"设计稿应放大适配可用区域: {fit_state}"
        else:
            assert fit_state["zoom"] == 0 and fit_state["shellH"] > fit_state["innerH"] - 30, f"设计稿未放大但本应能放大: {fit_state}"
        page.click("#uiLeaderToggle")
        page.wait_for_timeout(150)
        assert page.eval_on_selector("#uiLeaderToggle", "el => el.classList.contains('active')"), "开启牵引线后按钮应高亮"
        # UI 任务完成后会自动弹出设计检查面板；它浮在预览右侧，先关掉再悬停预览里的元素
        page.evaluate("""() => document.querySelector('#uiDesignCheckHost [data-dc-act="close"]')?.click()""")
        page.wait_for_function("() => !document.querySelector('#uiDesignCheckHost')?.classList.contains('open')", timeout=2000)
        fl.locator(".card").first.hover()
        page.wait_for_timeout(200)
        leader_panel = fl.locator("[data-forge-leader] > div:last-child").text_content()
        assert "元素:" in leader_panel and "display:" in leader_panel, leader_panel
        shot(page, "20c-UI页-牵引线CSS")
        page.click("#uiLeaderToggle")
        page.wait_for_timeout(150)
        assert not page.eval_on_selector("#uiLeaderToggle", "el => el.classList.contains('active')"), "再点一次应关闭牵引线"
        print("  · 牵引线: 悬停元素可查看 CSS，已注入放大脚本")
        # 没有 hash 路由的页面靠 target 注入点击脚本切页
        page.click('.ui-gcard[data-index="1"]')
        page.wait_for_timeout(300)
        target_src = page.eval_on_selector(".ui-stage-frame", "el => el.src")
        assert "querySelector" in target_src, target_src
        print("  · 原型转 UI: 2 个页面，设计稿 / target 预览都正常")

        # 代码 tab：VS Code 布局、语法高亮、修改保存、新建文件
        page.click('.tab[data-tab="code"]')
        page.wait_for_selector("#codeTree .code-tree-row.file", timeout=5000)
        tree_text = page.eval_on_selector("#codeTree", "el => el.textContent")
        assert "frontend" in tree_text and "backend" in tree_text and "App.vue" in tree_text, tree_text
        assert "node_modules" not in tree_text, tree_text
        tree_ui = page.evaluate("""() => {
          const dir = document.querySelector('.code-tree-row.dir[data-code-dir="frontend"]');
          const chev = dir?.querySelector('.ct-chev');
          const ico = dir?.querySelector('.ct-dir-ico');
          return {
            hasChevronSvg: !!chev?.querySelector('svg'),
            chevronOpen: !!chev?.classList.contains('open'),
            icoDisplay: ico ? getComputedStyle(ico).display : 'none',
            hasIndent: !!document.querySelector('.ct-indent'),
            hasSpacer: !!document.querySelector('.ct-chev-spacer'),
          };
        }""")
        assert tree_ui["hasChevronSvg"] and tree_ui["chevronOpen"], f"目录应使用 VSCode 风格箭头: {tree_ui}"
        assert tree_ui["icoDisplay"] != "none", f"目录图标应显示: {tree_ui}"
        assert tree_ui["hasIndent"] and tree_ui["hasSpacer"], tree_ui
        # 展开/收起箭头应旋转且隐藏子节点
        page.click('.code-tree-row.dir[data-code-dir="frontend"]')
        page.wait_for_timeout(120)
        assert page.eval_on_selector_all('.code-tree-row.file[data-code-file="frontend/src/App.vue"]', "els => els.length") == 0, "收起目录应隐藏子文件"
        assert not page.eval_on_selector('.code-tree-row.dir[data-code-dir="frontend"] .ct-chev', "el => el.classList.contains('open')"), "收起后箭头不应旋转"
        page.click('.code-tree-row.dir[data-code-dir="frontend"]')
        page.wait_for_timeout(120)
        assert page.eval_on_selector_all('.code-tree-row.file[data-code-file="frontend/src/App.vue"]', "els => els.length") == 1, "展开目录应显示子文件"
        page.click('.code-tree-row.file[data-code-file="frontend/src/App.vue"]')
        page.wait_for_selector("#codeEditArea", timeout=5000)
        bc = page.evaluate("""() => {
          const el = document.getElementById('codeBreadcrumb');
          return { text: el?.textContent || '', seps: el?.querySelectorAll('.cb-sep').length || 0, file: !!el?.querySelector('.cb-file') };
        }""")
        assert "frontend" in bc["text"] and "src" in bc["text"] and "App.vue" in bc["text"], bc
        assert bc["seps"] >= 2 and bc["file"], bc
        ed = page.evaluate("""() => {
          const ta = document.getElementById('codeEditArea');
          const hl = document.getElementById('codeHighlight');
          const gutter = document.getElementById('codeGutter');
          return {
            value: ta.value,
            lines: ta.value.split('\\n').length,
            gutterLines: gutter.children.length,
            tokens: hl.querySelectorAll('.tok-tag, .tok-kw, .tok-str').length,
            lang: document.getElementById('codeLangBadge').textContent,
            path: document.getElementById('codeStatusPath').textContent,
          };
        }""")
        assert "<template>" in ed["value"] and "示例商城" in ed["value"], ed
        assert ed["lines"] == ed["gutterLines"], ed
        assert ed["tokens"] >= 2, ed
        assert ed["lang"] == "Vue" and "App.vue" in ed["path"], ed
        # JSX/SVG 高亮不能乱码：字符串里的 http:// 不能被子注释正则切开，不能残留占位符
        page.click('.code-tree-row.file[data-code-file="frontend/src/StatusBar.jsx"]')
        page.wait_for_function("() => document.getElementById('codeEditArea')?.value.includes('StatusBar')", timeout=5000)
        hl_check = page.evaluate(r"""() => {
          const hl = document.getElementById('codeHighlight');
          return {
            html: hl.innerHTML,
            text: hl.textContent,
            strWithUrl: [...hl.querySelectorAll('.tok-str')].some((el) => el.textContent.includes('http://www.w3.org/2000/svg')),
            badComment: /tok-com[^>]*>\s*\/\/www\.w3\.org/.test(hl.innerHTML),
            hasNul: hl.innerHTML.includes('\u0000'),
            hasNumberPlaceholder: /tok-num">0<\/span>&lt;/.test(hl.innerHTML),
            tokens: hl.querySelectorAll('.tok-tag, .tok-str, .tok-num, .tok-kw').length,
          };
        }""")
        assert hl_check["strWithUrl"] and not hl_check["badComment"], hl_check
        assert not hl_check["hasNul"] and not hl_check["hasNumberPlaceholder"], hl_check
        assert "http://www.w3.org/2000/svg" in hl_check["text"] and hl_check["tokens"] >= 6, hl_check
        assert "StatusBar.jsx" in page.eval_on_selector("#codeBreadcrumb", "el => el.textContent")
        page.click('.code-tree-row.file[data-code-file="frontend/src/App.vue"]')
        page.wait_for_function("() => document.getElementById('codeEditArea')?.value.includes('示例商城')", timeout=5000)
        page.fill(
            "#codeEditArea",
            ed["value"] + "\n<!-- edited in code tab -->\n",
        )
        page.wait_for_function("() => !document.getElementById('codeSaveBtn').disabled", timeout=3000)
        assert page.eval_on_selector_all("#codeTabs .code-tab-dirty", "els => els.length") == 1, "修改后页签应显示未保存圆点"
        page.click("#codeSaveBtn")
        page.wait_for_function(
            "() => window.__lastCodeWrite && window.__lastCodeWrite.rel === 'frontend/src/App.vue'",
            timeout=5000,
        )
        saved_code = page.evaluate("window.__lastCodeWrite")
        assert "edited in code tab" in saved_code["content"], saved_code
        page.wait_for_function("() => document.querySelectorAll('#codeTabs .code-tab-dirty').length === 0", timeout=3000)

        # 插入新文件：自动建目录、出现在文件树并直接打开
        page.click("#codeNewFileBtn")
        page.wait_for_selector("#cnPath", timeout=3000)
        page.fill("#cnPath", "frontend/src/NewPanel.vue")
        page.click("#cnOk")
        page.wait_for_function(
            "() => window.__lastCodeCreate && window.__lastCodeCreate.rel === 'frontend/src/NewPanel.vue'",
            timeout=5000,
        )
        page.wait_for_selector('.code-tab[data-code-tab="frontend/src/NewPanel.vue"]', timeout=5000)
        assert "NewPanel.vue" in page.eval_on_selector("#codeTree", "el => el.textContent"), "新文件应加入文件树"
        assert page.eval_on_selector("#codeEditArea", "el => el.value") == "", "新文件应为空文件"
        shot(page, "25-代码页-VSCode编辑")

        # 右上角「审查代码」：只读审查 + 推送前检查（.gitignore / 敏感信息）
        page.click("#codeReviewBtn")
        page.wait_for_selector("#codeReviewPanel:not([hidden])", timeout=3000)
        page.wait_for_function(
            """() => {
              const v = document.querySelector('.crp-verdict.pass');
              const r = document.querySelector('.crp-report');
              return !!v && !!r && r.textContent.includes('审查结论');
            }""",
            timeout=6000,
        )
        pf_text = page.eval_on_selector(".crp-preflight", "el => el.textContent")
        assert ".gitignore 存在" in pf_text and "敏感信息检查" in pf_text, pf_text
        shot(page, "25b-代码页-审查通过")
        page.click("#codeReviewClose")
        page.wait_for_timeout(120)

        # git推送：点击后必须重新触发代码审查；未填写地址时弹窗要求填写 Git 地址
        page.evaluate("window.__codeReviewCount = 0; window.__gitPushCount = 0; window.__forge.setGitRemote('')")
        page.click("#codeGitPushBtn")
        page.wait_for_selector("#codeReviewPanel:not([hidden])", timeout=3000)
        page.wait_for_selector(".git-push-modal", timeout=7000)
        assert page.evaluate("window.__codeReviewCount || 0") >= 1, "点击 git推送 必须先进行代码审查"
        assert page.eval_on_selector("#gmUrl", "el => el.value") == "", "未填 Git 地址时应显示地址输入框"
        page.fill("#gmUrl", "https://github.com/demo/shop.git")
        page.click("#gmOk")
        page.wait_for_selector("#gmResult:not([hidden])", timeout=6000)
        push1 = page.evaluate("window.__lastGitPush")
        assert push1["url"] == "https://github.com/demo/shop.git", push1
        assert "REVIEW_VERDICT: PASS" in push1["reviewReport"], "推送时必须携带合格审查结论"
        gm_text = page.eval_on_selector("#gmResult", "el => el.textContent")
        assert "forge-dev" in gm_text and "共 2 个文件" in gm_text and "abc1234" in gm_text, gm_text
        assert page.evaluate("window.__gitPushCount") == 1
        shot(page, "25c-代码页-git推送结果")
        page.click("#gmOk")
        page.wait_for_timeout(160)

        # 已填写远程地址：点 git推送 仍会先审查，通过后自动创建 forge-dev 并推送
        page.click("#codeGitPushBtn")
        page.wait_for_function("() => window.__gitPushCount === 2", timeout=8000)
        assert page.evaluate("window.__codeReviewCount") >= 2, "每次 git推送 都必须重新审查"
        page.wait_for_selector("#gmResult:not([hidden])", timeout=5000)
        assert "forge-dev" in page.eval_on_selector("#gmResult", "el => el.textContent")
        shot(page, "25d-代码页-git自动推送")
        page.click("#gmOk")
        page.wait_for_timeout(160)

        # 审查不合格：阻止提交，不弹推送确认/上传
        page.evaluate("window.__reviewVerdict = 'FAIL'")
        page.click("#codeGitPushBtn")
        page.wait_for_function("() => !!document.querySelector('.crp-verdict.fail')", timeout=6000)
        page.wait_for_timeout(120)
        assert page.eval_on_selector_all(".git-push-modal", "els => els.length") == 0, "审查不合格必须阻止推送"
        assert "已阻止提交" in page.eval_on_selector(".crp-verdict.fail", "el => el.textContent")
        shot(page, "25e-代码页-审查不合格阻止推送")
        page.click("#codeReviewClose")
        page.wait_for_timeout(120)

        # 缺少 .gitignore / 发现敏感信息：即使模型结论 PASS 也必须阻止提交
        page.evaluate("""() => {
          window.__reviewVerdict = 'PASS';
          window.__preflight = {
            ok: false, gitignoreExists: false, sensitiveFiles: ['.env'],
            issues: [
              '项目根目录缺少 .gitignore：请先创建并忽略 .forge/、node_modules/、dist/、.env 等目录与文件',
              '即将提交敏感文件：.env',
            ],
            checkedFiles: 3,
          };
        }""")
        page.click("#codeGitPushBtn")
        page.wait_for_function("() => !!document.querySelector('.crp-verdict.fail')", timeout=6000)
        page.wait_for_timeout(120)
        assert page.eval_on_selector_all(".git-push-modal", "els => els.length") == 0, "推送前检查未通过必须阻止推送"
        pf_text = page.eval_on_selector(".crp-preflight", "el => el.textContent")
        assert ".gitignore" in pf_text and ".env" in pf_text, pf_text
        shot(page, "25f-代码页-推送前检查阻止提交")
        page.evaluate("window.__preflight = null")
        page.click("#codeReviewClose")
        page.wait_for_timeout(120)

        # 报告保存文件名规则 + 历史审查 + 一键修复 + 自动复查（复查报告）
        page.click('.code-tree-row.file[data-code-file="backend/src/main.py"]')
        page.wait_for_function("() => document.getElementById('codeEditArea')?.value.includes('FastAPI')", timeout=5000)
        page.evaluate("window.__reviewVerdict = 'FAIL'; window.__codeFixCount = 0; window.__lastCodeReview = null")
        page.click("#codeReviewBtn")
        page.wait_for_function("() => !!document.querySelector('.crp-verdict.fail')", timeout=6000)
        first_report_name = page.evaluate("window.__lastReviewReportName")
        import re as _re
        assert _re.match(r"^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2} 审查报告\.md$", first_report_name), first_report_name
        page.wait_for_selector("#codeReviewFixBtn", timeout=3000)
        page.wait_for_function(
            "() => (document.querySelector('.crp-actions')?.textContent || '').includes('已保存：')",
            timeout=4000,
        )
        assert "已保存：" in page.eval_on_selector(".crp-actions", "el => el.textContent"), "面板应显示已保存的报告文件名"
        shot(page, "25g-代码页-审查报告可一键修复")
        # 修复后模拟代码已清理：下一次复查应通过
        page.evaluate("window.__reviewVerdict = 'PASS'")
        page.click("#codeReviewFixBtn")
        page.wait_for_function(
            "() => window.__codeFixCount === 1 && window.__lastCodeReview && window.__lastCodeReview.recheck === true",
            timeout=8000,
        )
        page.wait_for_function("() => !!document.querySelector('.crp-verdict.pass')", timeout=6000)
        recheck_name = page.evaluate("window.__lastReviewReportName")
        assert _re.match(r"^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2} 复查报告\.md$", recheck_name), recheck_name
        assert page.evaluate("window.__lastCodeFix.report").startswith("REVIEW_VERDICT: FAIL"), "一键修复应携带当前审查报告"
        fixed_val = page.eval_on_selector("#codeEditArea", "el => el.value")
        assert "fixed by one-click repair" in fixed_val, "修复后应重新读取已打开的代码文件"
        page.wait_for_function(
            "() => (document.querySelector('.crp-actions')?.textContent || '').includes('复查报告')",
            timeout=4000,
        )
        assert "已保存：" in page.eval_on_selector(".crp-actions", "el => el.textContent") and "复查报告" in page.eval_on_selector(".crp-actions", "el => el.textContent")
        shot(page, "25h-代码页-一键修复后复查通过")
        # 历史审查报告：可查看历史审查与复查报告
        page.click("#codeReviewHistoryBtn")
        page.wait_for_selector(".code-review-history-modal", timeout=4000)
        page.wait_for_selector(".crh-item", timeout=4000)
        hist_text = page.eval_on_selector("#crhList", "el => el.textContent")
        assert "审查报告" in hist_text and "复查报告" in hist_text, hist_text
        page.wait_for_function("() => (document.querySelector('.crh-preview .crh-report')?.textContent || '').includes('审查结论')", timeout=4000)
        page.wait_for_timeout(260)
        shot(page, "25i-代码页-历史审查报告")
        page.click("#crhClose")
        page.wait_for_timeout(120)
        page.click("#codeReviewClose")
        page.wait_for_timeout(120)
        # 关掉审查面板后，顶部「审查历史」也能查看历史报告
        page.click("#codeReviewHistoryTopBtn")
        page.wait_for_selector(".code-review-history-modal .crh-item", timeout=4000)
        page.wait_for_function("() => (document.querySelector('.crh-preview .crh-report')?.textContent || '').includes('审查结论')", timeout=4000)
        page.click("#crhClose")
        page.wait_for_timeout(120)

        # 项目验收：静态检查 + 构建结果展示；未通过可一键自动修复并重新验收
        page.evaluate("window.__verifyCount = 0; window.__verifyFixCount = 0; window.__verifyReport = null; window.__verifyFixReport = null")
        page.click("#codeVerifyBtn")
        page.wait_for_selector(".overlay.verify-overlay .verify-verdict.pass", timeout=6000)
        assert page.evaluate("window.__verifyCount") == 1
        assert page.evaluate("window.__lastVerify.project") == "/Users/demo/Projects/shop"
        vtext = page.eval_on_selector(".verify-body", "el => el.textContent")
        assert "全部检查通过" in vtext and "前端构建" in vtext, vtext
        shot(page, "25j-代码页-项目验收通过")
        page.click("#verifyCloseBtn")
        page.wait_for_function("() => !document.querySelector('.overlay.verify-overlay')", timeout=2000)
        # 验收失败 → 自动修复（Claude）→ 通过
        page.evaluate("""() => {
          window.__verifyReport = {
            ok: false, kind: "pc", kindLabel: "PC Web",
            checks: [
              { id: "gitignore", label: "Git 忽略规则", ok: true, detail: ".gitignore 存在且已忽略 .forge/" },
              { id: "build", label: "前端构建", ok: false, detail: "npm run build 失败：Unexpected token '<'" },
            ],
            issues: ["【前端构建】npm run build 失败：Unexpected token '<'"],
            warnings: [".gitignore 建议补充忽略 .env"], buildAttempted: true, buildCommand: "npm run build",
            verifiedAt: "2026-12-16 10:00:00", durationMs: 1300,
          };
          window.__verifyFixReport = null;
        }""")
        page.click("#codeVerifyBtn")
        page.wait_for_selector(".overlay.verify-overlay", timeout=3000)
        page.click("#verifyRunBtn")
        page.wait_for_selector(".overlay.verify-overlay .verify-verdict.fail", timeout=6000)
        page.wait_for_selector("#verifyFixBtn", timeout=3000)
        assert "发现 1 项问题" in page.eval_on_selector(".verify-verdict.fail", "el => el.textContent")
        shot(page, "25k-代码页-项目验收未通过")
        page.click("#verifyFixBtn")
        page.wait_for_function("() => window.__verifyFixCount === 1", timeout=5000)
        page.wait_for_selector(".overlay.verify-overlay .verify-verdict.pass", timeout=5000)
        assert "已修复前端构建问题" in page.eval_on_selector(".verify-body", "el => el.textContent")
        shot(page, "25l-代码页-验收自动修复通过")
        page.click("#verifyCloseBtn")
        page.wait_for_timeout(120)
        # 需求 / 验收卡：改成和玩法页一样的独立页签（左右分屏编辑 + 实时预览），不再走顶栏弹窗
        page.evaluate("window.__productSpecContent = null; window.__productSpecSaved = null")
        assert page.query_selector(".topbar #openProductSpecBtn") is None, "需求验收卡应改为页签，不再保留顶栏按钮"
        page.click('.tab[data-tab="spec"]')
        page.wait_for_selector("#psContent", timeout=4000)
        assert page.evaluate("document.querySelector('.tab.active')?.dataset.tab") == "spec"
        assert "验收清单" in page.eval_on_selector("#psContent", "el => el.value")
        assert page.evaluate("window.__productSpecProject") == "/Users/demo/Projects/shop"
        assert page.query_selector(".gd-split .gd-pane-edit #psContent") is not None, "左侧应为需求卡 Markdown 编辑区"
        assert page.query_selector(".gd-split .gd-pane-preview #psPreview") is not None, "右侧应为实时预览区"
        assert "验收清单" in page.inner_text("#psPreview"), "初始预览应渲染需求卡内容"
        page.fill("#psContent", "# 示例商城 · 需求 / 验收卡\n## 验收清单\n- [ ] 下单流程可完整走通")
        page.wait_for_function("() => document.querySelector('#psPreview')?.textContent.includes('下单流程')", timeout=3000)
        assert page.query_selector("#psPreview li.md-task") is not None, "实时预览应渲染验收清单复选框"
        ps_btn_proto = page.eval_on_selector("#psGoProto", "el => el.getBoundingClientRect().height")
        ps_btn_save = page.eval_on_selector("#psSave", "el => el.getBoundingClientRect().height")
        assert abs(ps_btn_proto - ps_btn_save) <= 1, f"需求卡底部按钮高度不一致: {ps_btn_proto} vs {ps_btn_save}"
        page.click("#psSave")
        page.wait_for_function("() => (window.__productSpecSaved || '').includes('下单流程')", timeout=3000)
        page.wait_for_function("() => (document.getElementById('psStatus')?.textContent || '').includes('已保存')", timeout=3000)
        shot(page, "25m-需求验收卡页签")
        # 回到代码页，继续后面的启动 / 终端测试
        page.click('.tab[data-tab="code"]')
        page.wait_for_function("() => document.querySelector('.tab.active')?.dataset.tab === 'code'", timeout=3000)
        page.wait_for_timeout(150)

        # 代码页：一键启动 → 自动拉起终端、显示启动命令与输出；状态栏终端图标可切换
        page.click("#codeRunBtn")
        page.wait_for_function("() => (window.__terminalExecs || []).some(x => x.command.includes('npm run dev'))", timeout=4000)
        term_state = page.evaluate("""() => {
          const panel = document.getElementById('codeTerminal');
          const out = document.getElementById('codeTerminalOut');
          return {
            visible: panel && !panel.hidden,
            text: out?.textContent || '',
            runText: document.getElementById('codeRunBtn')?.textContent || '',
            hasToggle: !!document.getElementById('codeTerminalToggle')?.querySelector('svg'),
          };
        }""")
        assert term_state["visible"], "点击一键启动应自动拉起终端"
        assert "未检测到 frontend 依赖" in term_state["text"], term_state["text"]
        assert "会先安装后端依赖" in term_state["text"], term_state["text"]
        assert 'cd "backend" && npm install && cd .. && cd "frontend" && npm install && npm run dev' in term_state["text"], term_state["text"]
        assert "一键启动" in term_state["runText"] and not "启动中" in term_state["runText"], term_state
        execs = page.evaluate("window.__terminalExecs || []")
        assert execs and "npm run dev" in execs[-1]["command"], f"一键启动应该直接执行命令: {execs}"
        assert term_state["hasToggle"], "状态栏应有终端图标"
        page.evaluate("""() => {
          const p = window.__lastTerminalOpen?.project || '';
          window.__forge.emit('forge://terminal', {
            project: p, sessionId: 7, kind: 'output', data: 'VITE v5 ready in 300 ms\\n'
          });
        }""")
        page.wait_for_function("() => (document.getElementById('codeTerminalOut')?.textContent || '').includes('VITE v5 ready')", timeout=3000)
        # 终端里的 URL 支持 Ctrl / ⌘ + 点击打开（类似 VS Code）
        page.evaluate("""() => {
          const p = window.__lastTerminalOpen?.project || '';
          window.__forge.emit('forge://terminal', {
            project: p, sessionId: 7, kind: 'output', data: '  ➜  Local:   http://localhost:5173/\\n'
          });
        }""")
        page.wait_for_selector("#codeTerminalOut .ctm-link", timeout=3000)
        assert page.eval_on_selector("#codeTerminalOut .ctm-link", "el => el.dataset.url") == "http://localhost:5173/"
        page.eval_on_selector("#codeTerminalOut .ctm-link", "el => el.dispatchEvent(new MouseEvent('click', { bubbles: true, ctrlKey: true }))")
        page.wait_for_function("() => (window.__forge.opened || []).includes('http://localhost:5173/')", timeout=3000)
        # 拖动 / 全屏：终端高度可调，全屏只占代码区域（左侧目录仍可见）
        page.evaluate("""() => {
          const main = document.getElementById('codeMain');
          const term = document.getElementById('codeTerminal');
          const tree = document.querySelector('.code-explorer');
          return { main: !!main, term: !!term, tree: !!tree, h: term?.offsetHeight || 0 };
        }""")
        page.click("#codeTerminalMax")
        page.wait_for_timeout(120)
        max_state = page.evaluate("""() => {
          const main = document.getElementById('codeMain');
          const term = document.getElementById('codeTerminal');
          const tree = document.querySelector('.code-explorer');
          return {
            maxed: main?.classList.contains('terminal-max'),
            editorHidden: getComputedStyle(document.getElementById('codeEditorHost')).display === 'none',
            treeVisible: tree && tree.offsetWidth > 0,
            termH: term?.offsetHeight || 0,
            mainH: main?.clientHeight || 0,
          };
        }""")
        assert max_state["maxed"] and max_state["editorHidden"], f"终端应全屏代码区域: {max_state}"
        assert max_state["treeVisible"], f"终端全屏不能遮挡左侧目录: {max_state}"
        assert max_state["termH"] >= max_state["mainH"] - 4, f"全屏终端应铺满代码区域: {max_state}"
        page.click("#codeTerminalMax")
        page.wait_for_timeout(120)
        # 拖动顶部手柄：终端高度可调（默认也比旧版更高）
        before_h = page.eval_on_selector("#codeTerminal", "el => el.offsetHeight")
        assert before_h >= 300, f"终端默认高度应提高: {before_h}"
        box = page.locator("#codeTerminalResizer").bounding_box()
        page.mouse.move(box["x"] + box["width"] / 2, box["y"] + 2)
        page.mouse.down()
        page.mouse.move(box["x"] + box["width"] / 2, box["y"] - 90, steps=6)
        page.mouse.up()
        page.wait_for_timeout(120)
        after_h = page.eval_on_selector("#codeTerminal", "el => el.offsetHeight")
        assert after_h >= before_h + 60, f"拖动后终端应变高: {before_h} -> {after_h}"
        page.click("#codeTerminalToggle")
        assert page.eval_on_selector("#codeTerminal", "el => el.hidden"), "再点状态栏终端图标应收起终端"
        page.click("#codeTerminalToggle")
        assert not page.eval_on_selector("#codeTerminal", "el => el.hidden"), "点状态栏终端图标应展开终端"
        page.fill("#codeTerminalInput", "echo hi")
        page.press("#codeTerminalInput", "Enter")
        page.wait_for_function("() => (window.__terminalInputs || []).some(x => x.data === 'echo hi\\n')", timeout=3000)
        shot(page, "25j-代码页-一键启动终端")

        # 资源管理器右键菜单（参考 VS Code 精简版）：重命名 / 删除
        page.click('.code-tree-row.file[data-code-file="frontend/src/NewPanel.vue"]', button="right")
        page.wait_for_selector(".code-tree-menu .ctx-item", timeout=3000)
        menu_text = page.eval_on_selector(".code-tree-menu", "el => el.textContent")
        for want in ["打开", "在访达中显示", "在集成终端中打开", "复制路径", "复制相对路径", "重命名", "删除"]:
            assert want in menu_text, f"右键菜单缺少「{want}」: {menu_text}"
        page.click('.code-tree-menu [data-act="rename"]')
        page.wait_for_selector("#crnInput", timeout=3000)
        page.fill("#crnInput", "Renamed.vue")
        page.click("#crnOk")
        page.wait_for_selector('.code-tree-row.file[data-code-file="frontend/src/Renamed.vue"]', timeout=4000)
        page.click('.code-tree-row.file[data-code-file="frontend/src/Renamed.vue"]', button="right")
        page.click('.code-tree-menu [data-act="delete"]')
        page.wait_for_selector("#cfOk", timeout=3000)
        page.click("#cfOk")
        page.wait_for_function("() => !document.querySelector('.code-tree-row.file[data-code-file=\"frontend/src/Renamed.vue\"]')", timeout=4000)
        print("  · 代码页: 一键启动拉起终端、命令写入与右键菜单重命名/删除正常")

        # 状态栏工具（系统托盘 / 菜单栏）+ 全局快捷键 + 侧栏原位置录制图标
        rec_head = page.evaluate("""() => [...document.querySelectorAll('.head-actions .icon-btn')].map((b) => b.id)""")
        assert rec_head == ["recordBtn", "themeBtn", "settingsBtn"], f"录制图标应回到主题/设置左侧原位置: {rec_head}"
        assert page.evaluate("() => !document.getElementById('recWidget') && !!document.getElementById('recordBtn')"), "侧栏小组件已移除，恢复原位置录制图标"
        assert page.eval_on_selector("#recordBtn", "el => el.dataset.state") == "off", "录制图标默认应为空闲"
        # 倒计时 Esc 取消：状态栏/全局快捷键触发后按 Esc，不开始录制
        page.evaluate("() => { window.__recordingCountdownWait = 500; }")
        page.evaluate("() => window.__forge.emit('forge://menu', 'record-toggle')")
        page.wait_for_function("() => (window.__recordingCountdownCalls || 0) >= 1 && window.__recordingCountdownStatus === 'running'", timeout=2000)
        page.evaluate("() => window.__TAURI_INTERNALS__.invoke('recording_countdown_cancel')")
        page.wait_for_function("() => !document.getElementById('recordBtn')?.disabled && window.__recordingActive !== true", timeout=3000)
        assert page.evaluate("window.__recordingActive === true") is False, "倒计时按 Esc 取消后不应开始录制"
        page.evaluate("() => { window.__recordingCountdownWait = 0; window.__recordingCountdownStatus = 'running'; }")
        # 第一次未授权：从状态栏/菜单触发后弹出授权引导，并显示主窗口
        page.evaluate("window.__recordingPermissionGranted = false")
        page.evaluate("() => window.__forge.emit('forge://menu', 'record-toggle')")
        page.wait_for_selector(".rec-perm-overlay", timeout=3000)
        assert page.evaluate("window.__showMainWindowCalls >= 1"), "权限引导前应显示主窗口"
        perm_text = page.eval_on_selector(".rec-perm-overlay", "el => el.textContent")
        assert "屏幕录制" in perm_text and "打开系统设置" in perm_text and "我已授权" in perm_text, perm_text
        page.click("#rpOpen")
        page.wait_for_function("window.__screenSettingsOpened === 1", timeout=2000)
        page.click("#rpRetry")
        page.wait_for_function("() => !document.getElementById('rpStatus')?.hidden", timeout=2000)
        assert not page.eval_on_selector("#rpRestart", "el => el.hidden"), "权限未生效时应提供重启 Forge 入口"
        page.evaluate("window.__recordingPermissionGranted = true")
        page.click("#rpRetry")
        page.wait_for_function("window.__recordingActive === true", timeout=8000)
        page.wait_for_timeout(120)
        assert page.evaluate("window.__recordingCountdownCalls >= 1"), "开始录制前应弹出系统级 3-2-1 倒计时窗口"
        rec_on = page.evaluate("""() => ({
          startArgs: window.__recordingStartArgs || {},
          tray: window.__trayRecording || {},
          btnState: document.getElementById('recordBtn')?.dataset.state,
          btnActive: document.getElementById('recordBtn')?.classList.contains('active'),
        })""")
        assert rec_on["tray"].get("active") is True, f"录制中应同步状态栏工具: {rec_on}"
        assert isinstance(rec_on["tray"].get("elapsed"), str) and len(rec_on["tray"]["elapsed"]) == 5, rec_on
        assert rec_on["btnState"] == "on" and rec_on["btnActive"], f"侧栏录制图标应显示录制中: {rec_on}"
        assert "project" not in rec_on["startArgs"], f"全局录制不应传项目路径: {rec_on['startArgs']}"
        shot(page, "26-侧栏-高清录制中")
        # 录制是全局状态：切到别的项目仍保持录制中，不绑定任何项目
        page.click('.project-row[data-path="/Users/demo/Projects/tool"] .project-item')
        page.wait_for_function(
            """() => document.querySelector('.project-row[data-path="/Users/demo/Projects/tool"] .project-item.active')""",
            timeout=4000,
        )
        page.wait_for_timeout(150)
        assert page.evaluate("window.__recordingActive === true"), "切换项目不应中断录制"
        assert page.evaluate("window.__trayRecording && window.__trayRecording.active === true"), "切换项目后状态栏仍应显示录制中"
        assert page.eval_on_selector("#recordBtn", "el => el.dataset.state") == "on" and page.eval_on_selector("#recordBtn", "el => el.classList.contains('active')"), "切换项目后侧栏录制图标应保持录制中"
        shot(page, "26b-侧栏-切换项目录制仍高亮")
        page.click("#recordBtn")
        page.wait_for_function("window.__recordingSaved && window.__recordingSaved.target", timeout=5000)
        page.wait_for_timeout(180)
        saved_rec = page.evaluate("window.__recordingSaved")
        assert saved_rec["src"].endswith(".mov"), saved_rec
        assert saved_rec["target"] == "/Users/demo/Downloads/forge-录制-测试.mov", saved_rec
        assert "project" not in saved_rec, f"保存录制不应依赖项目: {saved_rec}"
        dlg = page.evaluate("window.__saveDialogArgs || null")
        assert dlg and "forge-录制-" in dlg["options"]["defaultPath"] and "Downloads" in dlg["options"]["defaultPath"], f"默认保存到 Downloads 并给默认文件名: {dlg}"
        assert page.evaluate("window.__trayRecording && window.__trayRecording.active === false"), "停止后状态栏应回到空闲"
        assert page.eval_on_selector("#recordBtn", "el => el.dataset.state") == "off" and not page.eval_on_selector("#recordBtn", "el => el.classList.contains('active')"), "停止后侧栏录制图标应恢复空闲"
        # 切回原项目继续后续测试
        page.click('.project-row[data-path="/Users/demo/Projects/shop"] .project-item')
        page.wait_for_function(
            """() => document.querySelector('.project-row[data-path="/Users/demo/Projects/shop"] .project-item.active')""",
            timeout=4000,
        )
        # 设置页可修改录制全局快捷键
        page.click("#settingsBtn")
        page.wait_for_selector("#setRecordShortcut", timeout=2000)
        assert "⌘" in page.input_value("#setRecordShortcut") or "Ctrl" in page.input_value("#setRecordShortcut"), "设置页应显示录制快捷键"
        page.click("#captureRecordShortcut")
        page.keyboard.down("Meta")
        page.keyboard.press("KeyJ")
        page.keyboard.up("Meta")
        assert page.eval_on_selector("#setRecordShortcut", "el => el.dataset.accel") == "CommandOrControl+J", "应捕获新的组合键"
        page.click("#saveSettings")
        page.wait_for_function("() => (window.__updateSettingsCalls || []).some(c => c.recordingShortcut === 'CommandOrControl+J')", timeout=2000)
        print("  · 状态栏录制/全局快捷键: 3-2-1 系统倒计时、授权引导、开始/停止、保存位置弹窗、快捷键修改正常")

        # 日志页：只看当前项目，且最新一条在最上面；用户输入单行显示、时间列加宽
        page.click('.tab[data-tab="logs"]')
        page.wait_for_selector(".log-row", timeout=5000)
        first = page.eval_on_selector(".log-row .log-time", "el => el.textContent")
        title = page.eval_on_selector(".log-toolbar .lt-title", "el => el.textContent")
        print(f"  · 日志: 标题={title!r} 第一条时间={first!r}")
        assert first == "2026-12-11 10:20:03", f"日志应倒序（最新在前），实际第一条={first}"
        assert "示例商城" in title, title
        log_style = page.evaluate("""() => {
          const row = document.querySelector('.log-row.log-user');
          const time = row?.querySelector('.log-time');
          const msg = row?.querySelector('.log-msg');
          const rows = [...document.querySelectorAll('.log-row')];
          return {
            hasUser: !!row,
            text: row?.textContent || '',
            rowWhite: row ? getComputedStyle(row).whiteSpace : '',
            timeWidth: time ? Math.round(time.getBoundingClientRect().width) : 0,
            timeWhite: time ? getComputedStyle(time).whiteSpace : '',
            msgWhite: msg ? getComputedStyle(msg).whiteSpace : '',
            msgOverflow: msg ? getComputedStyle(msg).textOverflow : '',
            msgTruncated: msg ? msg.scrollWidth > msg.clientWidth : false,
            maxHeight: Math.max(...rows.map((r) => r.getBoundingClientRect().height)),
          };
        }""")
        assert log_style["hasUser"] and "用户输入" in log_style["text"], log_style
        assert log_style["rowWhite"] == "nowrap", log_style
        assert log_style["timeWhite"] == "nowrap" and log_style["timeWidth"] >= 160, log_style
        assert log_style["msgWhite"] == "nowrap" and log_style["msgOverflow"] == "ellipsis", log_style
        assert log_style["msgTruncated"], f"超长日志正文应单行省略而不是换行: {log_style}"
        assert log_style["maxHeight"] <= 40, f"日志应保持单行，不应换行撑高: {log_style}"
        shot(page, "17-日志-按项目倒序")

        # 日志筛选：按级别与时间范围过滤，参数需传到后端
        page.select_option("#logLevel", "ERROR")
        page.wait_for_function("() => (window.__getLogsCalls || []).some(c => c.level === 'ERROR')", timeout=3000)
        page.wait_for_function("() => document.querySelectorAll('.log-row').length === 1", timeout=3000)
        assert "切换当前项目" in page.inner_text(".log-row .log-msg"), "级别筛选后应只剩 ERROR 日志"
        page.fill("#logSince", "2026-12-11")
        page.fill("#logUntil", "2026-12-11")
        page.wait_for_function("() => (window.__getLogsCalls || []).some(c => c.since === '2026-12-11' && c.until === '2026-12-11')", timeout=3000)
        page.wait_for_function("() => document.querySelectorAll('.log-row').length === 0", timeout=3000)
        page.select_option("#logLevel", "ALL")
        page.wait_for_function("() => document.querySelectorAll('.log-row').length >= 2", timeout=3000)
        page.fill("#logSince", "")
        page.fill("#logUntil", "")
        page.wait_for_function("() => document.querySelectorAll('.log-row').length >= 2", timeout=3000)

        # 本地诊断包导出：用户选目录 → 只调用 export_diagnostics（无上传步骤），结果提示含计数与本地说明
        page.evaluate("window.__openDialogPath = '/Users/demo/Downloads'")
        page.click("#exportDiagnostics")
        page.wait_for_function("() => (window.__exportDiagCalls || []).length > 0", timeout=3000)
        diag_args = page.evaluate("window.__exportDiagCalls[0]")
        assert diag_args["dest"] == "/Users/demo/Downloads", diag_args
        assert diag_args["project"] and "示例商城" not in diag_args["project"], diag_args
        page.wait_for_selector(".diag-result.diag-ok", timeout=3000)
        diag_text = page.inner_text(".diag-result")
        for want in ["诊断包已在本机生成", "未上传", "forge-diagnostics-20261218-120000", "日志 4 条", "失败项 1 条", "manifest.json"]:
            assert want in diag_text, f"诊断结果提示缺少「{want}」: {diag_text}"
        assert "本机" in page.inner_text(".log-local-note"), "应明确提示诊断包仅在本机生成"
        assert page.evaluate("document.querySelectorAll('.diag-result script').length === 0"), "诊断包路径必须转义"
        shot(page, "17a-日志-筛选与诊断包导出")

        # 导出失败时给可操作的错误提示，并恢复按钮
        page.evaluate("window.__diagExportFail = true")
        page.click("#exportDiagnostics")
        page.wait_for_selector(".diag-result.diag-error", timeout=3000)
        assert "请确认所选目录可写后重试" in page.inner_text(".diag-result"), "导出失败应给人话提示"
        assert not page.eval_on_selector("#exportDiagnostics", "el => el.disabled"), "失败后按钮应可重试"
        page.evaluate("window.__diagExportFail = false")

        def extra_page(kind=None):
            pg = browser.new_page(viewport={"width": 1360, "height": 860}, device_scale_factor=2)
            pg.on("pageerror", lambda e: errors.append(str(e)))
            if kind:
                pg.add_init_script(
                    "try { localStorage.setItem('__mockProjectKind', %s); } catch (e) {}" % json.dumps(kind)
                )
            pg.add_init_script(STUB)
            pg.goto(url)
            pg.wait_for_timeout(700)
            return pg

        # 新建项目弹窗：选择小程序 / uni-app 时显示开发者工具路径，可自动检测并保存
        page2 = extra_page()
        page2.click("#newProjectBtn")
        page2.wait_for_selector("#segKind", timeout=3000)
        assert page2.evaluate("document.getElementById('dynDevtools')?.children.length") == 0, "PC 类型不应显示开发者工具输入"
        page2.click('#segKind button[data-v="miniprogram"]')
        page2.wait_for_selector("#gDevtoolsPath", timeout=2000)
        assert "微信开发者工具" in page2.eval_on_selector("#devtoolsField label", "el => el.textContent")
        assert page2.eval_on_selector("#gDevtoolsPath", "el => el.value").endswith("wechatwebdevtools.app/Contents/MacOS/cli")
        page2.fill("#gDevtoolsPath", "")
        page2.click("#detectDevtoolsPath")
        page2.wait_for_function("() => document.getElementById('gDevtoolsPath').value.endsWith('/cli')", timeout=2000)
        assert page2.evaluate("window.__detectCalls") == 1
        page2.wait_for_function("() => (window.__updateSettingsCalls || []).some(c => 'wechatDevtoolsPath' in c)", timeout=2000)
        page2.click('#segKind button[data-v="uniapp"]')
        page2.wait_for_function("() => (document.querySelector('#devtoolsField label')?.textContent || '').includes('HBuilderX')", timeout=2000)
        assert page2.eval_on_selector("#gDevtoolsPath", "el => el.value").endswith("HBuilderX.app/Contents/MacOS/cli")
        page2.fill("#gDevtoolsPath", "/custom/HBuilderX.app")
        page2.eval_on_selector("#gDevtoolsPath", "el => { el.dispatchEvent(new Event('input', { bubbles: true })); el.blur(); }")
        page2.wait_for_function("() => (window.__updateSettingsCalls || []).some(c => c.hbuilderxPath === '/custom/HBuilderX.app')", timeout=2000)
        # 小游戏类型：9 个引擎选项（6 个可用 + Cocos / Unity / Talos Engine 置灰待开发），必须选择横屏 / 竖屏比例
        page2.click('#segKind button[data-v="minigame"]')
        page2.wait_for_selector("#segFrontend", timeout=2000)
        game_engines = page2.eval_on_selector_all("#segFrontend button", "els => els.map(e => e.dataset.v)")
        assert game_engines == ["phaser", "pixi", "three", "canvas", "godot", "laya", "talos", "cocos", "unity"], f"小游戏引擎选项不对: {game_engines}"
        assert page2.eval_on_selector('#segFrontend button.active', "el => el.dataset.v") == "phaser"
        for pending_engine in ["cocos", "unity", "talos"]:
            btn = page2.query_selector(f'#segFrontend button[data-v="{pending_engine}"]')
            assert "pending" in (btn.get_attribute("class") or ""), f"{pending_engine} 应当置灰待开发"
            assert btn.get_attribute("aria-disabled") == "true"
            assert "待开发" in btn.inner_text(), btn.inner_text()
        assert "游戏引擎" in page2.eval_on_selector("#dynFrontend label", "el => el.textContent")
        assert page2.evaluate("document.querySelectorAll('#dynUi .field').length") == 0, "小游戏不应显示 Web UI 组件库选择"
        assert page2.eval_on_selector('#segBackend button.active', "el => el.dataset.v") == "none", "小游戏后端应默认无"
        assert "不生成数据库" in page2.eval_on_selector("#dbLine", "el => el.textContent")
        hint_text = page2.eval_on_selector("#gameEngineHint", "el => el.textContent")
        assert "Phaser 3" in hint_text and "纯代码" in hint_text and "命令行" in hint_text, hint_text
        # 置灰引擎点击只提示待开发，不改变当前选择
        page2.click('#segFrontend button[data-v="cocos"]', force=True)
        page2.wait_for_function("() => document.body.textContent.includes('Cocos Creator 引擎待开发，敬请期待')", timeout=2000)
        assert page2.eval_on_selector('#segFrontend button.active', "el => el.dataset.v") == "phaser", "点击待开发引擎不应改变选择"
        hint_text = page2.eval_on_selector("#gameEngineHint", "el => el.textContent")
        assert "Cocos Creator 引擎待开发" in hint_text and "当前仍使用 Phaser 3" in hint_text, hint_text
        page2.click('#segFrontend button[data-v="unity"]', force=True)
        page2.wait_for_function("() => document.body.textContent.includes('Unity 引擎待开发，敬请期待')", timeout=2000)
        assert page2.eval_on_selector('#segFrontend button.active', "el => el.dataset.v") == "phaser"
        # Godot / LayaAir 可用
        page2.click('#segFrontend button[data-v="godot"]')
        page2.wait_for_function("() => document.getElementById('gameEngineHint')?.textContent.includes('Godot 4')", timeout=2000)
        assert page2.eval_on_selector('#segFrontend button.active', "el => el.dataset.v") == "godot"
        page2.click('#segFrontend button[data-v="laya"]')
        page2.wait_for_function("() => document.getElementById('gameEngineHint')?.textContent.includes('LayaAir 3')", timeout=2000)
        assert page2.eval_on_selector('#segFrontend button.active', "el => el.dataset.v") == "laya"
        # Talos Engine 仅 Windows + 邀请制，置灰待开发：点击只提示且不改变选择
        page2.click('#segFrontend button[data-v="talos"]', force=True)
        page2.wait_for_function("() => document.body.textContent.includes('Talos Engine 引擎待开发，敬请期待')", timeout=2000)
        assert page2.eval_on_selector('#segFrontend button.active', "el => el.dataset.v") == "laya", "点击待开发的 Talos 不应改变选择"
        hint_text = page2.eval_on_selector("#gameEngineHint", "el => el.textContent")
        assert "Talos Engine 引擎待开发" in hint_text and "当前仍使用 LayaAir 3" in hint_text, hint_text
        # 横屏 / 竖屏必须可选，并标注比例
        page2.wait_for_selector("#segOrientation", timeout=2000)
        orientation_opts = page2.eval_on_selector_all("#segOrientation button", "els => els.map(e => [e.dataset.v, e.textContent])")
        assert orientation_opts == [["landscape", "横屏（16:9）"], ["portrait", "竖屏（9:16）"]], orientation_opts
        assert page2.eval_on_selector("#segOrientation button.active", "el => el.dataset.v") == "landscape"
        assert "960×540" in page2.eval_on_selector("#orientationHint", "el => el.textContent")
        page2.click('#segOrientation button[data-v="portrait"]')
        page2.wait_for_function("() => document.getElementById('orientationHint')?.textContent.includes('540×960')", timeout=2000)
        assert page2.eval_on_selector("#segOrientation button.active", "el => el.dataset.v") == "portrait"
        # 提交时把类型 / 引擎 / 方向一起传给后端（选型硬门禁）
        page2.fill("#gName", "竖屏小游戏")
        page2.fill("#gDir", "/Users/demo/Projects")
        page2.fill("#gBrief", "做一个横版跑酷小游戏（描述与所选选型冲突也必须按竖屏 / Godot 生成）")
        page2.click("#doGen")
        page2.wait_for_function("() => window.__lastPlanArgs && window.__lastGenerateArgs", timeout=3000)
        plan_args = page2.evaluate("window.__lastPlanArgs")
        gen_args = page2.evaluate("window.__lastGenerateArgs")
        assert plan_args["kind"] == "minigame" and plan_args["orientation"] == "portrait", plan_args
        assert gen_args["opts"]["kind"] == "minigame", gen_args
        assert gen_args["opts"]["frontend"] == "laya", gen_args
        assert gen_args["opts"]["orientation"] == "portrait", gen_args
        print("  · 新建项目: 小游戏支持 Godot / LayaAir，Cocos / Unity / Talos Engine 置灰待开发，横竖屏比例与选型参数正确提交")
        page2.close()
        print("  · 新建项目: 小程序 / uni-app 开发者工具路径可录入、自动检测并持久保存")

        # 导入项目弹窗：小游戏识别出竖屏方向，可改横屏并随导入参数提交
        imp_page = extra_page()
        imp_page.click("#importProjectBtn")
        imp_page.wait_for_selector("#impKind", timeout=3000)
        assert imp_page.eval_on_selector('#impKind button.active', "el => el.dataset.v") == "minigame"
        assert imp_page.eval_on_selector("#impOrientationField", "el => el.hidden") is False
        assert imp_page.eval_on_selector('#impOrientation button.active', "el => el.dataset.v") == "portrait"
        imp_page.click('#impOrientation button[data-v="landscape"]')
        imp_page.click("#doImport")
        imp_page.wait_for_function("() => !!window.__lastImportArgs", timeout=3000)
        imp_args = imp_page.evaluate("window.__lastImportArgs")
        assert imp_args["kind"] == "minigame" and imp_args["orientation"] == "landscape", imp_args
        imp_page.close()
        print("  · 导入项目: 小游戏方向识别 / 修改并随导入提交正常")

        # 小程序代码页一键启动：唤醒微信开发者工具，而不是跑终端启动命令
        mini_page = extra_page("miniprogram")
        mini_page.click(".project-item")
        mini_page.wait_for_timeout(300)
        mini_page.click('.tab[data-tab="code"]')
        mini_page.wait_for_timeout(500)
        mini_page.click("#codeRunBtn")
        mini_page.wait_for_function("() => (window.__devtoolsLaunches || []).length === 1", timeout=3000)
        mini_launch = mini_page.evaluate("window.__devtoolsLaunches[0]")
        assert mini_launch["project"] == "/Users/demo/Projects/shop" and mini_launch["platform"] is None, mini_launch
        assert mini_page.evaluate("(window.__terminalExecs || []).length") == 0, "小程序启动应唤醒开发者工具而不是跑终端命令"
        mini_page.close()

        # 小游戏项目专属页签：多出「玩法」，原型 / UI 改名，并可在玩法页编辑保存设计卡
        game_page = extra_page("minigame")
        game_page.wait_for_selector(".project-item", timeout=5000)
        game_page.click(".project-item")
        game_page.wait_for_timeout(400)
        game_tabs = game_page.eval_on_selector_all(
            ".tabs .tab", "els => els.map(e => [e.dataset.tab, e.textContent.trim()])"
        )
        assert game_tabs == [
            ["chat", "对话"], ["design", "玩法"], ["proto", "玩法原型"],
            ["ui", "界面/HUD"], ["code", "代码"], ["bugs", "缺陷"], ["logs", "日志"],
        ], f"小游戏页签不对: {game_tabs}"
        game_page.click('.tab[data-tab="design"]')
        game_page.wait_for_selector("#gdContent", timeout=5000)
        assert "核心循环" in game_page.eval_on_selector("#gdContent", "el => el.value"), "应加载默认玩法设计卡"
        assert game_page.evaluate("window.__gameDesignProject") == "/Users/demo/Projects/shop"
        # 左右分屏：左边 Markdown 编辑，右边实时高亮渲染
        assert game_page.query_selector(".gd-split .gd-pane-edit #gdContent") is not None, "左侧应为 Markdown 编辑区"
        assert game_page.query_selector(".gd-split .gd-pane-preview #gdPreview") is not None, "右侧应为实时预览区"
        assert "核心循环" in game_page.inner_text("#gdPreview"), "初始预览应渲染设计卡内容"
        assert game_page.query_selector("#gdPreview .md-h") is not None, "预览应渲染 Markdown 标题"
        edit_box = game_page.eval_on_selector("#gdContent", "el => { const r = el.getBoundingClientRect(); return { x: r.x, w: r.width, h: r.height }; }")
        prev_box = game_page.eval_on_selector("#gdPreview", "el => { const r = el.getBoundingClientRect(); return { x: r.x, w: r.width, h: r.height }; }")
        assert prev_box["x"] > edit_box["x"] + 100, f"预览应在编辑区右侧: {edit_box} / {prev_box}"
        assert abs(prev_box["h"] - edit_box["h"]) <= 2, f"左右面板高度应一致: {edit_box} / {prev_box}"
        # 底部两个按钮高度一致
        btn_proto = game_page.eval_on_selector("#gdGoProto", "el => el.getBoundingClientRect().height")
        btn_save = game_page.eval_on_selector("#gdSave", "el => el.getBoundingClientRect().height")
        assert abs(btn_proto - btn_save) <= 1, f"底部按钮高度不一致: {btn_proto} vs {btn_save}"
        game_page.fill("#gdContent", "# 玩法设计卡\n\n## 核心循环\n- 开始 → 吃金币 → 结算 → 重开\n- [ ] 验收项\n\n**重点** `HUD`")
        game_page.wait_for_function("() => document.querySelector('#gdPreview')?.textContent.includes('吃金币')", timeout=3000)
        assert game_page.query_selector("#gdPreview .md-h2") is not None, "实时预览应更新标题"
        assert game_page.query_selector("#gdPreview li.md-task") is not None, "实时预览应渲染验收清单复选框"
        assert game_page.inner_text("#gdPreview").find("✓") < 0, "未勾选的验收项不应显示勾"
        assert game_page.query_selector("#gdPreview strong") is not None and game_page.query_selector("#gdPreview code") is not None, "实时预览应渲染加粗与行内代码"
        assert "吃金币" in game_page.eval_on_selector("#gdContent", "el => el.value"), "编辑区内容应保留"
        game_page.click("#gdSave")
        game_page.wait_for_function("() => (window.__gameDesignSaved || '').includes('吃金币')", timeout=3000)
        game_page.wait_for_function("() => (document.getElementById('gdStatus')?.textContent || '').includes('已保存')", timeout=3000)
        # 素材 / 动画：仅小游戏顶栏有入口，可导入本机文件、看到校验问题与提醒、登记角色动作帧规格并保存
        assert game_page.query_selector("#openGameAssetsBtn") is not None, "小游戏顶栏应有「素材/动画」入口"
        game_page.click("#openGameAssetsBtn")
        game_page.wait_for_selector(".ga-overlay .ga-file", timeout=4000)
        assert game_page.evaluate("window.__gameAssetsProject") == "/Users/demo/Projects/shop"
        ga_sub = game_page.inner_text("#gaSub")
        assert "Phaser" in ga_sub and "frontend/public/assets" in ga_sub and "assets/" in ga_sub, ga_sub
        assert game_page.eval_on_selector_all(".ga-file", "els => els.length") == 2
        assert game_page.query_selector(".ga-banner.error") is not None, "应显示校验错误横幅"
        assert "无法整除" in game_page.inner_text(".ga-banner.error")
        assert game_page.query_selector(".ga-banner.warn") is not None, "应显示体积提醒横幅"
        assert game_page.query_selector(".ga-file[data-file=\"hero_walk.png\"] .ga-kind") is not None
        assert game_page.eval_on_selector('.ga-file[data-file="hero_walk.png"] .ga-anim', "el => el.value") == "idle:0-3"
        shot(game_page, "29-小游戏-素材动画面板")

        # 导入本机文件：只传选中路径，新文件写入清单并提示另存说明
        game_page.evaluate("window.__openDialogPaths = ['/tmp/picked/run.json']")
        game_page.click("#gaImportBtn")
        game_page.wait_for_selector('.ga-file[data-file="run.json"]', timeout=4000)
        ga_imp = game_page.evaluate("window.__gameAssetsImportArgs")
        assert ga_imp["project"] == "/Users/demo/Projects/shop" and ga_imp["paths"] == ["/tmp/picked/run.json"], ga_imp
        assert game_page.query_selector(".ga-banner.info") is not None and "另存" in game_page.inner_text(".ga-banner.info")
        assert game_page.eval_on_selector_all(".ga-file", "els => els.length") == 3
        # 帧宽帧高只填一个时前端拦截，不提交
        game_page.fill('.ga-file[data-file="hero_walk.png"] .ga-fh', "")
        game_page.click('.ga-file[data-file="hero_walk.png"] .ga-save')
        game_page.wait_for_function("() => document.body.textContent.includes('帧宽和帧高要同时填写')", timeout=3000)
        assert game_page.evaluate("window.__gameAssetsSavedMeta") is None, "校验不通过不应调用保存"
        # 填写角色 / 动作 / 帧规格 / fps 并保存，校验问题被清掉
        game_page.fill('.ga-file[data-file="hero_walk.png"] .ga-fh', "32")
        game_page.fill('.ga-file[data-file="hero_walk.png"] .ga-fw', "32")
        game_page.fill('.ga-file[data-file="hero_walk.png"] .ga-fps', "12")
        game_page.fill('.ga-file[data-file="hero_walk.png"] .ga-role', "hero")
        game_page.fill('.ga-file[data-file="hero_walk.png"] .ga-anim', "idle:0-3; run:4-7")
        game_page.fill('.ga-file[data-file="hero_walk.png"] .ga-note', "跑动循环")
        game_page.click('.ga-file[data-file="hero_walk.png"] .ga-save')
        game_page.wait_for_function("() => window.__gameAssetsSavedMeta && window.__gameAssetsSavedMeta.file === 'hero_walk.png'", timeout=4000)
        ga_meta = game_page.evaluate("window.__gameAssetsSavedMeta")
        assert ga_meta["project"] == "/Users/demo/Projects/shop", ga_meta
        assert ga_meta["meta"] == {
            "kind": "", "role": "hero", "animation": "idle:0-3; run:4-7",
            "frameWidth": 32, "frameHeight": 32, "fps": 12, "note": "跑动循环",
        }, ga_meta
        game_page.wait_for_function("() => !document.querySelector('.ga-overlay .ga-banner.error')", timeout=4000)
        assert game_page.query_selector(".ga-overlay .ga-banner.warn") is not None, "保存后提醒横幅仍应保留"
        assert game_page.eval_on_selector('.ga-file[data-file="hero_walk.png"] .ga-fw', "el => el.value") == "32"
        shot(game_page, "29b-小游戏-素材导入与保存")

        # 刷新与 Esc 关闭
        game_page.click("#gaRefreshBtn")
        game_page.wait_for_timeout(200)
        game_page.keyboard.press("Escape")
        game_page.wait_for_function("() => !document.querySelector('.ga-overlay')", timeout=3000)

        # 玩法原型页的一句话提示改成玩法循环描述
        game_page.click('.tab[data-tab="proto"]')
        game_page.wait_for_timeout(500)
        game_page.close()
        # 非小游戏项目不出现「玩法」页签，也没有素材 / 动画入口
        assert page.query_selector('.tab[data-tab="design"]') is None, "非小游戏项目不应有玩法设计页签"
        assert page.query_selector("#openGameAssetsBtn") is None, "非小游戏项目不应有素材 / 动画入口"
        print("  · 小游戏专属流程: 「玩法」设计卡页签 / 玩法原型 / 界面HUD 改名，保存设计卡正常；其它类型不受影响")

        # uni-app 代码页一键启动：先选运行平台，再唤醒 HBuilderX
        uni_page = extra_page("uniapp")
        uni_page.click(".project-item")
        uni_page.wait_for_timeout(300)
        uni_page.click('.tab[data-tab="code"]')
        uni_page.wait_for_timeout(500)
        uni_page.click("#codeRunBtn")
        uni_page.wait_for_selector(".uniapp-platform-overlay .platform-item", timeout=3000)
        assert uni_page.eval_on_selector_all(".platform-item", "els => els.length") >= 4
        uni_page.click("#upCancel")
        uni_page.wait_for_function("() => !document.querySelector('.uniapp-platform-overlay')", timeout=2000)
        assert uni_page.evaluate("(window.__devtoolsLaunches || []).length") == 0, "取消平台选择后不应打开 HBuilderX"
        uni_page.click("#codeRunBtn")
        uni_page.wait_for_selector(".platform-item[data-platform='mp-weixin']", timeout=3000)
        uni_page.click(".platform-item[data-platform='mp-weixin']")
        uni_page.wait_for_function("() => (window.__devtoolsLaunches || []).length === 1", timeout=3000)
        uni_launch = uni_page.evaluate("window.__devtoolsLaunches[0]")
        assert uni_launch["platform"] == "mp-weixin", uni_launch
        uni_page.wait_for_function("() => document.body.textContent.includes('目标平台：微信小程序')", timeout=2000)
        uni_page.close()
        print("  · 代码页: 小程序唤醒微信开发者工具、uni-app 选平台后唤醒 HBuilderX 正常")

        # 侧栏操作行：新建项目 / 导入项目同一行，宽度比 3:2；页脚工具库、版本号、GitHub 地址与作者
        page.wait_for_function("() => document.getElementById('sideVersion')?.textContent === 'v1.0.3'", timeout=4000)
        side = page.evaluate("""() => {
          const n = document.getElementById('newProjectBtn').getBoundingClientRect();
          const i = document.getElementById('importProjectBtn').getBoundingClientRect();
          const foot = document.querySelector('.sidebar-foot');
          const tool = document.getElementById('toolLibBtn');
          const ver = document.getElementById('sideVersion');
          const repo = document.getElementById('sideRepo');
          return {
            sameRow: Math.abs(n.top - i.top) <= 1 && Math.abs(n.height - i.height) <= 1,
            newLeft: n.left, newRight: n.right, impLeft: i.left, impRight: i.right,
            ratio: n.width / i.width,
            toolTop: tool.getBoundingClientRect().top,
            verTop: ver.getBoundingClientRect().top,
            footText: foot.textContent,
            repoText: repo.textContent,
          };
        }""")
        assert side["sameRow"], f"新建 / 导入按钮应在同一行且等高: {side}"
        assert side["impLeft"] >= side["newRight"] - 1, f"导入按钮应在新建按钮右侧: {side}"
        assert abs(side["ratio"] - 1.5) <= 0.06, f"新建 / 导入宽度比应为 3:2: {side['ratio']}"
        assert side["toolTop"] < side["verTop"], "工具库应位于版本号上方"
        assert "工具库" in side["footText"], side["footText"]
        assert "v1.0.3" in side["footText"] and "作者 ysanyu" in side["footText"], side["footText"]
        assert "github.com/ysanyu/forge-ai-workbench" in side["repoText"], side["repoText"]
        # 点「工具库」：右侧主面板整体切成工具箱版面；方形卡片上方图、下方工具名，一行多个
        page.click("#toolLibBtn")
        page.wait_for_selector(".toolbox-page", timeout=2000)
        tbox = page.evaluate("""() => {
          const grid = document.getElementById('toolboxGrid');
          const video = document.getElementById('toolboxVideo');
          const art = video.querySelector('.toolbox-art').getBoundingClientRect();
          const name = video.querySelector('.toolbox-name').getBoundingClientRect();
          const card = video.getBoundingClientRect();
          const desc = video.querySelector('.toolbox-desc');
          const descRect = desc.getBoundingClientRect();
          const topbar = document.querySelector('.main .topbar');
          const cols = getComputedStyle(grid).gridTemplateColumns.split(' ').filter(Boolean).length;
          return {
            topbarHidden: topbar ? getComputedStyle(topbar).display === 'none' : false,
            gridDisplay: getComputedStyle(grid).display,
            cols,
            cardRatio: card.width / card.height,
            artAboveName: art.bottom <= name.top + 1,
            videoName: video.querySelector('.toolbox-name').textContent.trim(),
            cards: grid.querySelectorAll('.toolbox-card').length,
            btnActive: document.getElementById('toolLibBtn').classList.contains('active'),
            backText: document.getElementById('toolboxBack')?.textContent.trim() || '',
            descText: desc.textContent.trim(),
            descVisible: desc.scrollHeight <= desc.clientHeight + 1 && descRect.bottom <= card.bottom + 1 && descRect.right <= card.right + 1,
          };
        }""")
        assert tbox["topbarHidden"], f"工具库打开后项目顶栏应隐藏: {tbox}"
        assert tbox["gridDisplay"] == "grid", f"工具卡片应使用网格排列: {tbox}"
        assert tbox["cols"] >= 3, f"一屏应一行排多个工具卡片: {tbox}"
        assert 0.94 <= tbox["cardRatio"] <= 1.06, f"工具卡片应为方形: {tbox['cardRatio']}"
        assert tbox["artAboveName"], "工具卡片应上方图片、下方工具名"
        assert tbox["videoName"] == "短视频解析导出", tbox
        assert "导出到本地" in tbox["descText"], tbox
        assert tbox["descVisible"], f"工具卡片描述应完整显示、不能被裁剪: {tbox}"
        assert tbox["cards"] >= 2, f"工具箱应有工具卡片和占位卡: {tbox}"
        assert tbox["btnActive"], "工具库按钮应有激活态"
        assert "返回" in tbox["backText"], tbox
        shot(page, "27a-工具箱版面-方形卡片网格")
        # 点工具卡片：不弹窗，右侧主面板直接展示工具应用页面
        page.click("#toolboxVideo")
        page.wait_for_selector(".vt-page", timeout=2000)
        assert page.query_selector(".vt-modal") is None and page.query_selector(".overlay.vt-overlay") is None, "工具应用不应以弹窗形式打开"
        assert page.evaluate("() => getComputedStyle(document.querySelector('.main .topbar')).display === 'none'"), "工具应用页面应占满右侧主面板"
        assert page.query_selector("#vtBack") is not None, "工具应用页面应有返回上一层按钮"
        assert page.query_selector("#vtDirInput") is None and page.query_selector('[data-act="pickDir"]') is None, "不应再让用户选择导出目录"
        page.wait_for_function("() => document.querySelector('.vt-engines')?.textContent.includes('yt-dlp')", timeout=2000)
        assert "内置解析 抖音 / B站" in page.inner_text(".vt-engines")
        page.wait_for_function("() => document.querySelectorAll('.vt-history-item').length >= 2", timeout=2000)
        assert "旧视频.mp4" in page.inner_text(".vt-history"), "导出历史应通过扫描默认目录列出已有文件"
        # 目录条移除：标题右边提供「打开目录」按钮，点击调用系统打开导出目录
        assert page.query_selector(".vt-history-dir") is None, "导出历史标题下方不再显示目录条"
        dir_pos = page.evaluate("""() => {
          const title = document.querySelector('.vt-history-title').getBoundingClientRect();
          const btn = document.querySelector('.vt-history-head [data-act="openExportDir"]');
          if (!btn) return null;
          const r = btn.getBoundingClientRect();
          return { text: btn.textContent.trim(), rightOfTitle: r.left >= title.right - 1 && Math.abs(r.top - title.top) < 24 };
        }""")
        assert dir_pos and "打开目录" in dir_pos["text"] and dir_pos["rightOfTitle"], f"导出历史标题右边应有「打开目录」按钮: {dir_pos}"
        page.click('.vt-history-head [data-act="openExportDir"]')
        page.wait_for_function("() => (window.__forge.openedPaths || []).includes('/Users/demo/Downloads/ForgeVideos')", timeout=2000)
        # 上下结构：上方导出列表 + 默认置底的解析窗口；使用方式收进 tooltip；列表区域可滚动
        layout = page.evaluate("""() => {
          const hist = document.querySelector('.vt-history').getBoundingClientRect();
          const dock = document.getElementById('vtDock').getBoundingClientRect();
          const body = document.querySelector('.vt-page-body').getBoundingClientRect();
          const list = document.querySelector('.vt-history-list');
          const tip = document.querySelector('.vt-tip-pop');
          const ts = tip ? getComputedStyle(tip) : null;
          const top = document.querySelector('.vt-top');
          const bodyEl = document.querySelector('.vt-page-body');
          const bcs = getComputedStyle(bodyEl);
          return {
            histBottom: hist.bottom, dockTop: dock.top, dockBottom: dock.bottom, bodyBottom: body.bottom,
            listOverflow: list ? getComputedStyle(list).overflowY : '',
            tipVisibility: ts ? ts.visibility : '', tipOpacity: ts ? Number(ts.opacity) : -1,
            hasGuide: !!document.querySelector('.vt-guide'),
            hasLayout: !!document.querySelector('.vt-layout'),
            padLeft: bcs.paddingLeft, padRight: bcs.paddingRight,
            topMax: getComputedStyle(top).maxWidth, dockMax: getComputedStyle(document.getElementById('vtDock')).maxWidth,
            topWidth: top.getBoundingClientRect().width,
            bodyInner: bodyEl.clientWidth - parseFloat(bcs.paddingLeft) - parseFloat(bcs.paddingRight),
          };
        }""")
        assert not layout["hasGuide"] and not layout["hasLayout"], f"使用方式应改为 tooltip，旧引导块 / 左右两栏布局应移除: {layout}"
        assert layout["padLeft"] == "24px" and layout["padRight"] == "24px", f"工具页左右间距应与项目页一致（24px）: {layout}"
        assert layout["topMax"] == "none" and layout["dockMax"] == "none", f"内容区不应再限制最大宽度导致左右大留白: {layout}"
        assert abs(layout["topWidth"] - layout["bodyInner"]) <= 2, f"上下区域应撑满主面板内容宽度: {layout}"
        assert layout["histBottom"] <= layout["dockTop"] + 1, f"导出列表应在上方、解析窗口在下方: {layout}"
        assert 0 <= layout["bodyBottom"] - layout["dockBottom"] <= 32, f"解析窗口应默认置底: {layout}"
        assert layout["listOverflow"] == "auto", f"列表区域应可独立滚动: {layout}"
        assert layout["tipVisibility"] == "hidden", f"使用方式 tooltip 默认应隐藏: {layout}"
        # 解析方案文案改为「本地方案」；输入框只保留单一边框（聚焦不出双框）且高度足够显示完整提示
        method_text = page.inner_text(".vt-method-tag")
        assert "本地方案" in method_text and "find-skills" not in method_text, f"解析方案文案应改为「本地方案」: {method_text}"
        ta_info = page.evaluate("""() => {
          const ta = document.getElementById('vtInput');
          ta.focus();
          const cs = getComputedStyle(ta);
          return {
            rows: ta.rows, minHeight: parseFloat(cs.minHeight), height: ta.getBoundingClientRect().height,
            outlineStyle: cs.outlineStyle, outlineWidth: parseFloat(cs.outlineWidth || '0'),
            focusVisible: ta.matches(':focus-visible'),
          };
        }""")
        assert ta_info["rows"] >= 3, f"解析输入框应至少 3 行高，避免文案显示不全: {ta_info}"
        assert ta_info["minHeight"] >= 70 and ta_info["height"] >= 74, f"解析输入框高度应足够显示提示文案: {ta_info}"
        assert ta_info["outlineStyle"] == "none" or ta_info["outlineWidth"] == 0, f"解析输入框聚焦不应再出现外圈第二层框: {ta_info}"
        page.mouse.move(4, 4)
        assert page.query_selector(".vt-tip") is not None and "使用方式" in page.inner_text(".vt-tip")
        page.hover(".vt-tip")
        page.wait_for_function("() => { const el = document.querySelector('.vt-tip-pop'); const cs = getComputedStyle(el); return cs.visibility === 'visible' && Number(cs.opacity) > 0.9; }", timeout=2000)
        assert "使用方式" in page.inner_text(".vt-tip-pop") and "解析链接" in page.inner_text(".vt-tip-pop")
        page.mouse.move(4, 4)
        # 首帧缩略图：进入列表后懒加载，渲染出 img.ready
        page.wait_for_function("() => document.querySelectorAll('.vt-thumb-img.ready').length >= 1", timeout=3000)
        assert page.evaluate("() => (window.__videoThumbPaths || []).some(p => p && (p.endsWith('旧视频.mp4') || p.endsWith('图文_01.jpg')))"), "列表应请求视频首帧缩略图"
        page.fill("#vtInput", "7.43 复制打开抖音，看看【测试】https://www.bilibili.com/video/BV1GJ411x7h7/ 复制此链接")
        page.click('[data-act="parse"]')
        page.wait_for_function("() => window.__videoParseInput && window.__videoParseInput.includes('BV1GJ411x7h7')", timeout=2000)
        # 解析链接后自动导出：窗口只显示进度，不再出现结果卡片 / 手动导出按钮 / 已导出结果块
        page.wait_for_function("() => document.querySelector('#vtProgressText')?.textContent.includes('测试视频.mp4') && document.querySelector('#vtProgressText')?.textContent.includes('%')", timeout=2000)
        assert page.query_selector(".vt-result") is None and page.query_selector(".vt-done") is None and page.query_selector('[data-act="export"]') is None, "解析链接应自动导出，不再显示结果卡片与手动导出按钮"
        assert page.evaluate("() => window.__videoExportArgs?.dir") == "/Users/demo/Downloads/ForgeVideos"
        assert page.evaluate("() => window.__videoExportArgs?.info?.title?.includes('测试视频')"), "应把解析结果直接交给自动导出"
        page.wait_for_function("() => document.querySelector('.vt-history-item.highlight')?.textContent.includes('测试视频.mp4')", timeout=3000)
        assert "已自动导出 1 个文件到本地" in page.inner_text(".toast"), page.inner_text(".toast")
        hl_info = page.evaluate("""() => { const el = document.querySelector('.vt-history-item.highlight'); if (!el) return null; const cs = getComputedStyle(el); return { name: el.querySelector('.vt-history-name')?.textContent.trim() || '', bg: cs.backgroundColor, border: cs.borderColor }; }""")
        assert hl_info and hl_info["name"] == "测试视频.mp4" and hl_info["bg"] != "rgba(0, 0, 0, 0)", f"导出完成后应高亮对应记录: {hl_info}"
        page.wait_for_function("() => document.querySelector('.vt-history')?.textContent.includes('测试视频.mp4')", timeout=3000)
        page.wait_for_function("() => document.querySelectorAll('.vt-thumb-img.ready').length >= 1", timeout=3000)
        page.wait_for_function("() => (window.__videoThumbPaths || []).some(p => p && p.endsWith('测试视频.mp4'))", timeout=3000)
        rows = page.evaluate("""() => Array.from(document.querySelectorAll('.vt-history-item')).map(item => ({ name: item.querySelector('.vt-history-name')?.textContent.trim() || '', buttons: Array.from(item.querySelectorAll('.vt-history-item-actions button')).map(b => b.textContent.trim()) }))""")
        assert rows and all(len(r["buttons"]) == 2 and r["buttons"][0] == "打开" and r["buttons"][1] in ("解析", "解析报告", "解析中…") for r in rows), f"导出历史每行右侧应有两个按钮: {rows}"
        row_map = {r["name"]: r["buttons"][1] for r in rows}
        assert row_map.get("测试视频.mp4") == "解析", f"还没生成拆解报告时应显示可点击「解析」: {row_map}"
        assert row_map.get("旧视频.mp4") == "解析", f"未解析文件应显示可点击「解析」: {row_map}"
        page.click('.vt-history-item [data-act="openHistoryFile"]')
        page.wait_for_function("() => (window.__forge.openedPaths || []).some(p => p && p.endsWith('测试视频.mp4'))", timeout=2000)
        test_path = "/Users/demo/Downloads/ForgeVideos/测试视频.mp4"
        old_path = "/Users/demo/Downloads/ForgeVideos/旧视频.mp4"
        # 点击「解析」：进入解析过程视图（阶段进度）
        page.locator(".vt-history-item", has_text="测试视频.mp4").locator('[data-act="parseHistoryFile"]').click()
        page.wait_for_selector(".vt-history-detail-view .vt-parse-job", timeout=3000)
        page.wait_for_function("() => document.querySelector('.vt-history-detail-view .vt-parse-steps')?.textContent.includes('正在本地转写语音')", timeout=3000)
        assert page.evaluate("() => window.__videoHistoryParseArgs?.path") == test_path
        assert "测试视频.mp4" in page.inner_text(".vt-parse-job-name")
        shot(page, "27d-解析过程")
        # 返回上一页：后台继续解析，列表按钮显示 loading
        page.click('[data-act="closeHistoryDetail"]')
        page.wait_for_function("() => !document.querySelector('.vt-history-detail-view') && document.querySelectorAll('.vt-history-item').length >= 2", timeout=2000)
        test_row = page.locator(".vt-history-item", has_text="测试视频.mp4")
        assert "解析中" in test_row.inner_text(), test_row.inner_text()
        assert test_row.locator('.vt-history-item-actions button').nth(1).locator(".spinner").count() == 1, "正在解析的按钮应显示 loading"
        assert test_row.locator('.vt-history-state.parsing').count() == 1
        # 同时发起另一条解析：互不串，两个按钮都可点击查看各自解析过程
        page.locator(".vt-history-item", has_text="旧视频.mp4").locator('[data-act="parseHistoryFile"]').click()
        page.wait_for_function("() => window.__videoHistoryParseArgs?.path === '/Users/demo/Downloads/ForgeVideos/旧视频.mp4'", timeout=3000)
        assert "旧视频.mp4" in page.inner_text(".vt-parse-job-name")
        page.click('[data-act="closeHistoryDetail"]')
        page.wait_for_function("() => document.querySelectorAll('.vt-history-item .vt-history-state.parsing').length === 2", timeout=2000)
        page.locator(".vt-history-item", has_text="测试视频.mp4").locator('[data-act="parseHistoryFile"]').click()
        page.wait_for_selector(".vt-parse-job", timeout=2000)
        assert "测试视频.mp4" in page.inner_text(".vt-parse-job-name"), "点击 loading 按钮应查看对应视频的解析过程"
        page.wait_for_function("() => document.querySelector('.vt-parse-steps')?.textContent.includes('Claude')", timeout=3000)
        page.click('[data-act="closeHistoryDetail"]')
        # 后台解析完成后：按钮变「解析报告」、状态已解析、弹出通知
        page.wait_for_function("() => Array.from(document.querySelectorAll('.vt-history-item')).filter(el => el.textContent.includes('已解析')).length >= 2 && !document.querySelector('.vt-history-item .vt-history-state.parsing')", timeout=6000)
        page.wait_for_function("() => document.querySelector('.toast')?.textContent.includes('视频拆解报告已生成')", timeout=2000)
        test_row = page.locator(".vt-history-item", has_text="测试视频.mp4")
        assert test_row.locator('.vt-history-item-actions button').nth(1).inner_text().strip() == "解析报告", "拆解完成后按钮应变为「解析报告」"
        assert "已解析" in test_row.inner_text()
        old_row = page.locator(".vt-history-item", has_text="旧视频.mp4")
        assert old_row.locator('.vt-history-item-actions button').nth(1).inner_text().strip() == "解析报告", "旧文件拆解完成后按钮应变为「解析报告」"
        assert "已解析" in old_row.inner_text()
        # 「解析报告」：读取已缓存的本机拆解报告，展示视频拆解五节 + 复制报告路径
        test_row.locator('[data-act="viewHistoryParse"]').click()
        page.wait_for_selector(".vt-history-detail-view .vt-md .md-h1", timeout=3000)
        assert page.evaluate("() => window.__videoHistoryDetailArgs?.path") == test_path
        detail_md = page.inner_text(".vt-md")
        assert "视频拆解｜【官方 MV】测试视频" in detail_md, detail_md
        for sec in ("视频讲了什么", "内容脉络与分段拆解", "技术点与手法", "亮点与可复用结构", "速记与行动清单", "分析依据"):
            assert sec in detail_md, f"视频拆解报告应包含「{sec}」: {detail_md}"
        assert len(page.query_selector_all(".vt-md .md-h2")) >= 5, "拆解报告应渲染出多个分节标题"
        assert page.query_selector(".vt-md blockquote") is not None, "拆解报告引用块应美化渲染"
        assert page.query_selector(".vt-md .md-h1") is not None
        actions = page.evaluate("""() => Array.from(document.querySelectorAll('.vt-hd-actions button')).map(b => b.textContent.trim())""")
        assert len(actions) >= 2 and actions[0] == "打开文件" and actions[1] == "复制路径", f"解析报告应在打开文件右边提供复制路径按钮: {actions}"
        report_path = page.locator('[data-act="copyReportPath"]').get_attribute("data-path")
        assert report_path == "/Users/demo/Downloads/ForgeVideos/.forge-reports/v1-测试视频.md", report_path
        page.click('[data-act="copyReportPath"]')
        page.wait_for_function("() => window.__copiedText && window.__copiedText.includes('.forge-reports')", timeout=2000)
        assert page.evaluate("() => window.__copiedText") == report_path
        assert "已复制报告路径" in page.inner_text(".toast"), page.inner_text(".toast")
        shot(page, "27c-导出历史-视频拆解")
        page.click(".vt-md a")
        page.wait_for_function("() => (window.__forge.opened || []).includes('https://www.bilibili.com/video/BV1GJ411x7h7/')", timeout=2000)
        page.click('[data-act="closeHistoryDetail"]')
        page.wait_for_function("() => !document.querySelector('.vt-history-detail-view') && document.querySelectorAll('.vt-history-item').length >= 2", timeout=2000)
        # 旧文件报告同样可重看
        page.locator(".vt-history-item", has_text="旧视频.mp4").locator('[data-act="viewHistoryParse"]').click()
        page.wait_for_selector(".vt-history-detail-view .vt-md .md-h1", timeout=3000)
        assert page.evaluate("() => window.__videoHistoryDetailArgs?.path") == old_path
        local_md = page.inner_text(".vt-md")
        assert "视频拆解｜旧视频" in local_md and "视频讲了什么" in local_md and "技术点与手法" in local_md and "平台：本地文件" in local_md and "旧视频.mp4" in local_md, local_md
        assert "复制路径" in page.inner_text(".vt-hd-actions")
        page.click('[data-act="closeHistoryDetail"]')
        page.wait_for_function("() => !document.querySelector('.vt-history-detail-view') && document.querySelectorAll('.vt-history-item').length >= 2", timeout=2000)
        # 解析服务设置：保存 Key 后状态变为已配置（界面不回显 Key 本身）
        page.click('[data-act="toggleAdv"]')
        page.wait_for_selector("#vtKeyInput", timeout=2000)
        page.fill("#vtKeyInput", "ak_test_key")
        page.click('[data-act="saveKey"]')
        page.wait_for_function("() => document.querySelector('.vt-engines')?.textContent.includes('已配置')", timeout=2000)
        assert page.evaluate("() => window.__videoApiKeySaved") == "ak_test_key"
        assert page.eval_on_selector("#vtKeyInput", "el => el.value") == ""
        shot(page, "27b-工具库-短视频解析导出")
        # 断言失败路径会给出可读错误
        page.click('[data-act="clear"]')
        page.fill("#vtInput", "fail")
        page.click('[data-act="parse"]')
        page.wait_for_selector(".vt-banner.error", timeout=2000)
        assert "测试失败" in page.inner_text(".vt-banner.error")
        # 本地字幕 / 静音粗剪：选中一条视频 → 转写 → 校对 → 检测静音 → 勾选剪除 → 预览 → 导出
        page.locator(".vt-history-item", has_text="旧视频.mp4").locator('[data-act="viewHistoryParse"]').click()
        page.wait_for_selector(".vt-edit", timeout=3000)
        page.wait_for_function("() => !!document.querySelector('.vt-page')?.getAttribute('data-vt-session')", timeout=3000)
        page.wait_for_selector(".vt-cue", timeout=3000)
        assert page.eval_on_selector_all(".vt-cue", "els => els.length") == 2, "转写后应有 2 条可编辑字幕"
        page.fill(".vt-cue-text", "已校对字幕")
        page.click('[data-act="saveSubtitles"]')
        page.wait_for_function("() => (window.__subtitleSave || []).length === 1", timeout=2000)
        assert "已校对字幕" in page.evaluate("window.__subtitleSave[0][0].text")
        page.fill("#vtNoiseDb", "-38")
        page.fill("#vtMinSilence", "600")
        page.click('[data-act="silenceDetect"]')
        page.wait_for_selector(".vt-silence", timeout=3000)
        assert page.evaluate("window.__silenceArgs[0].noiseDb") == -38, "静音阈值应传给后端"
        assert page.evaluate("window.__silenceArgs[0].minSilenceMs") == 600, "最短静音时长应传给后端"
        page.click('[data-cut="0"]')
        page.click('[data-act="previewCuts"]')
        page.wait_for_selector(".vt-cut-preview", timeout=2000)
        assert "剪除" in page.inner_text(".vt-cut-preview"), "预览应显示保留 / 剪除时长"
        page.click('[data-act="exportCuts"]')
        page.wait_for_selector(".vt-cut-result", timeout=3000)
        assert page.evaluate("window.__cutExport[0].cuts.length") == 1, "应导出勾选的静音段"
        assert page.evaluate("window.__cutExport[0].burn === true"), "烧录字幕开关应传给后端"
        shot(page, "27c-工具库-字幕与静音粗剪")
        # 列表区域独立滚动：文件多时只滚动列表本身，解析窗口仍固定在底部
        page.evaluate("""() => {
          const dir = window.__videoExportDir || "/Users/demo/Downloads/ForgeVideos";
          const base = window.__videoHistoryFiles || [];
          const extra = Array.from({ length: 24 }, (_, i) => ({
            name: `批量_${i}.mp4`, path: `${dir}/批量_${i}.mp4`,
            bytes: 1024 * (i + 1), modifiedAt: 1765500000000 - i * 1000,
            kind: "video", ext: "mp4",
          }));
          window.__videoHistoryFiles = [...base, ...extra];
        }""")
        page.click('[data-act="refreshHistory"]')
        page.wait_for_function("() => document.querySelectorAll('.vt-history-item').length >= 20", timeout=3000)
        scroll_info = page.evaluate("""() => {
          const list = document.querySelector('.vt-history-list');
          const dock = document.getElementById('vtDock').getBoundingClientRect();
          const body = document.querySelector('.vt-page-body').getBoundingClientRect();
          return {
            overflowY: getComputedStyle(list).overflowY,
            scrollH: list.scrollHeight, clientH: list.clientHeight,
            dockAtBottom: 0 <= body.bottom - dock.bottom && body.bottom - dock.bottom <= 32,
          };
        }""")
        assert scroll_info["overflowY"] == "auto" and scroll_info["scrollH"] > scroll_info["clientH"], f"文件多时列表应只在列表区域内滚动: {scroll_info}"
        assert scroll_info["dockAtBottom"], f"列表滚动时解析窗口应保持在底部: {scroll_info}"
        # 点工具页左上角「返回工具库」回到上一层工具箱，而不是直接回项目
        page.click("#vtBack")
        page.wait_for_function("() => !document.querySelector('.vt-page') && !!document.querySelector('.toolbox-page')", timeout=2000)
        assert page.query_selector(".toolbox-page") is not None, "返回上一层应回到工具箱版面"

        # ---- 第二个工具：Blender 建模 + Cycles 渲染 ----
        tbox2 = page.evaluate("""() => {
          const cards = Array.from(document.querySelectorAll('#toolboxGrid .toolbox-card'));
          const b = document.getElementById('toolboxBlender');
          const desc = b ? b.querySelector('.toolbox-desc') : null;
          return {
            cards: cards.length,
            hasBlender: !!b,
            blenderName: b ? b.querySelector('.toolbox-name').textContent.trim() : '',
            blenderDesc: desc ? desc.textContent.trim() : '',
            ids: cards.map((c) => c.id || 'more'),
          };
        }""")
        assert tbox2["hasBlender"], f"工具箱应有第二个工具卡片: {tbox2}"
        assert tbox2["cards"] >= 3, f"工具箱应有两个工具卡片 + 更多占位卡: {tbox2}"
        assert "Blender" in tbox2["blenderName"] and "Cycles" in tbox2["blenderDesc"], tbox2
        assert "5 个工具" in page.inner_text("#toolLibBtn"), "侧栏工具库应显示 5 个工具"
        assert page.query_selector(".tool-lib-hint") is None, "侧栏工具库下方不再显示会变长的工具名称提示"
        page.click("#toolboxBlender")
        page.wait_for_selector("#btPage", timeout=2000)
        assert page.query_selector(".vt-modal") is None, "Blender 工具也不应以弹窗打开"
        assert page.evaluate("() => getComputedStyle(document.querySelector('.main .topbar')).display === 'none'"), "Blender 工具页应占满右侧主面板"
        assert page.query_selector("#btBack") is not None, "Blender 工具页应有返回工具库按钮"
        page.wait_for_function("() => document.querySelector('.bt-dock .vt-engines')?.textContent.includes('Blender 5.3.0')", timeout=2000)
        engines = page.inner_text(".bt-dock .vt-engines")
        assert "Cycles CPU" in engines and "Claude CLI 可用" in engines, f"Blender 工具页应显示运行环境: {engines}"
        assert "Blender + Cycles" in page.inner_text(".bt-dock .vt-method-tag")
        # 识别「使用方式」tooltip 与上下结构布局（作品记录在上、描述窗口置底）
        bl_layout = page.evaluate("""() => {
          const hist = document.querySelector('.vt-history').getBoundingClientRect();
          const dock = document.getElementById('btDock').getBoundingClientRect();
          const body = document.querySelector('.vt-page-body').getBoundingClientRect();
          const bodyEl = document.querySelector('.vt-page-body');
          const bcs = getComputedStyle(bodyEl);
          const tip = document.querySelector('.vt-tip-pop');
          return {
            histBottom: hist.bottom, dockTop: dock.top, dockBottom: dock.bottom, bodyBottom: body.bottom,
            padLeft: bcs.paddingLeft, padRight: bcs.paddingRight,
            tipVisibility: tip ? getComputedStyle(tip).visibility : '',
            tipText: tip ? tip.textContent : '',
          };
        }""")
        assert bl_layout["padLeft"] == "24px" and bl_layout["padRight"] == "24px", f"Blender 工具页左右间距应为 24px: {bl_layout}"
        assert bl_layout["histBottom"] <= bl_layout["dockTop"] + 1, f"作品记录应在上方、描述窗口在下方: {bl_layout}"
        assert 0 <= bl_layout["bodyBottom"] - bl_layout["dockBottom"] <= 32, f"描述窗口应默认置底: {bl_layout}"
        assert bl_layout["tipVisibility"] == "hidden" and "Cycles" in bl_layout["tipText"], f"使用方式应放在 tooltip: {bl_layout}"
        page.wait_for_function("() => document.querySelectorAll('.bt-history-list .vt-history-item').length >= 1", timeout=2000)
        page.wait_for_function("() => document.querySelectorAll('.bt-thumb-img.ready').length >= 1", timeout=3000)
        assert page.evaluate("() => (window.__blenderThumbPaths || []).some(p => p && p.endsWith('render.png'))"), "作品记录应请求缩略图"
        assert "隔窗拍下鸟群飞过雪谷的瞬间" in page.inner_text(".bt-history-list")
        # 查看历史作品：显示大图预览 + 元信息 + 操作按钮
        page.click('.bt-history-list [data-act="previewWork"]')
        page.wait_for_selector("#btPreview .bt-preview-img", timeout=2000)
        assert page.evaluate("() => (window.__blenderPreviewPaths || []).some(p => p && p.endsWith('render.png'))"), "查看作品应请求大图预览"
        prev_text = page.inner_text("#btPreview")
        assert "720×1280" in prev_text and "Cycles CPU" in prev_text and "打开图片" in prev_text and "打开所在目录" in prev_text, prev_text
        page.click('#btPreview [data-act="openWork"]')
        page.wait_for_function("() => (window.__forge.openedPaths || []).some(p => p.endsWith('/3d-20261217-101500-snow/render.png'))", timeout=2000)
        page.click('#btPreview [data-act="closePreview"]')
        page.wait_for_selector(".bt-history-list", timeout=2000)
        # 示例、画幅 / 画质 / 模式切换
        page.click('[data-act="useSampleNext"]')
        assert "雪谷" in page.input_value("#btInput") or "雨夜" in page.input_value("#btInput"), "「试试示例」应填入示例场景描述"
        page.click('[data-act="setAspect"][data-val="16:9"]')
        page.click('[data-act="setQuality"][data-val="draft"]')
        page.click('[data-act="setMode"][data-val="video"]')
        assert "动画" in page.inner_text("#btDock") and "fps" in page.inner_text("#btDock"), "切换到动画应显示时长与帧率选项"
        page.click('[data-act="setMode"][data-val="still"]')
        page.fill("#btInput", "雪谷小镇清晨，阳光照在木屋屋顶上")
        page.click("#btGenerateBtn")
        page.wait_for_function("() => window.__blenderGenerateArgs && window.__blenderGenerateArgs.prompt.includes('雪谷小镇清晨')", timeout=2000)
        gen_args = page.evaluate("() => window.__blenderGenerateArgs")
        assert gen_args["aspect"] == "16:9" and gen_args["quality"] == "draft" and gen_args["mode"] == "still", f"生成参数应传给后端: {gen_args}"
        # 生成过程中：按钮禁用、底部进度条 + 上方左右分栏过程面板
        page.wait_for_selector(".bt-progress", timeout=2000)
        page.wait_for_function("() => document.querySelector('.bt-progress')?.textContent.includes('Claude')", timeout=2000)
        assert page.is_disabled("#btGenerateBtn"), "生成中按钮应禁用"
        assert page.is_disabled("#btInput"), "生成中描述输入框应禁用"
        split_info = page.evaluate("""() => {
          const main = document.querySelector('.bt-split-main').getBoundingClientRect();
          const panel = document.getElementById('btProcessPanel').getBoundingClientRect();
          const title = document.getElementById('btProcessPanel').querySelector('.vt-history-title')?.textContent || '';
          return { mainW: main.width, panelW: panel.width, title, collapsed: document.getElementById('btProcessPanel').classList.contains('collapsed') };
        }""")
        assert abs(split_info["mainW"] - split_info["panelW"]) <= 4, f"作品记录与运行过程应左右等分: {split_info}"
        assert "运行过程" in split_info["title"] and not split_info["collapsed"], split_info
        # 过程日志持续追加并自动滚动到最新一条
        page.wait_for_function("""() => {
          const el = document.getElementById('btProcessLog');
          return !!el && el.querySelectorAll('.bt-process-line').length >= 10;
        }""", timeout=3000)
        page.wait_for_function("""() => {
          const el = document.getElementById('btProcessLog');
          return !!el && el.scrollHeight > el.clientHeight + 40 && el.scrollTop + el.clientHeight >= el.scrollHeight - 4;
        }""", timeout=3000)
        proc = page.evaluate("""() => {
          const el = document.getElementById('btProcessLog');
          const lines = Array.from(el.querySelectorAll('.bt-process-line'));
          const last = lines[lines.length - 1];
          return {
            count: lines.length,
            scrollTop: el.scrollTop, scrollH: el.scrollHeight, clientH: el.clientHeight,
            lastText: last ? last.textContent : '',
            hasTime: lines.every((l) => /\\d{2}:\\d{2}:\\d{2}/.test(l.querySelector('.bt-process-time')?.textContent || '')),
            hasSpinner: !!(last && last.querySelector('.spinner')),
          };
        }""")
        assert proc["count"] >= 10 and "Claude" in page.inner_text("#btProcessLog"), f"运行过程应显示具体步骤: {proc}"
        page.wait_for_selector("#btLiveArtifacts", timeout=2000)
        live_info = page.evaluate("""() => ({
          hiddenHistory: !document.getElementById('btHistory'),
          items: Array.from(document.querySelectorAll('#btLiveArtifacts .bt-live-item')).map(el => el.textContent.trim()),
          thumbs: document.querySelectorAll('#btLiveArtifacts img.bt-thumb-img').length,
          dir: window.__blenderLiveArtifactDir || '',
          imagePaths: window.__blenderLiveImagePaths || [],
        })""")
        assert live_info["hiddenHistory"], "生成过程中左侧应切换为实时产物库"
        assert any("scene.py" in x for x in live_info["items"]) and any("frame_0001.png" in x for x in live_info["items"]), live_info
        assert live_info["thumbs"] >= 1 and "forge-blender" in live_info["dir"], live_info
        assert any("frame_000" in p for p in live_info["imagePaths"]), "应拉取实时帧缩略图"
        assert proc["hasTime"], f"每条运行过程应带时间戳: {proc}"
        assert proc["scrollTop"] + proc["clientH"] >= proc["scrollH"] - 4, f"运行过程应自动滚动到最新: {proc}"
        page.wait_for_function("() => document.querySelector('#btProcessLog')?.textContent.includes('渲染帧 9/24')", timeout=2000)
        assert "预计剩余" in page.inner_text("#btProcessLog"), "逐帧日志应显示预计剩余时间"
        pct = page.evaluate("() => document.querySelector('.bt-progress .vt-progress-bar span')?.style.width")
        assert pct and float(pct.replace('%','')) >= 37, f"进度条应使用真实帧进度: {pct}"
        shot(page, "27c-工具库-Blender运行过程")
        # 右侧过程面板可向右收起，再展开
        page.click('#btProcessPanel [data-act="toggleProcess"]')
        page.wait_for_selector(".bt-process-panel.collapsed", timeout=2000)
        collapsed_w = page.evaluate("() => document.getElementById('btProcessPanel').getBoundingClientRect().width")
        assert collapsed_w <= 44, f"运行过程收起后应变为右侧窄条: {collapsed_w}"
        assert page.query_selector("#btProcessLog") is None, "收起后过程日志应隐藏"
        page.click('.bt-process-panel.collapsed [data-act="toggleProcess"]')
        page.wait_for_selector("#btProcessLog", timeout=2000)
        expanded_w = page.evaluate("() => document.getElementById('btProcessPanel').getBoundingClientRect().width")
        assert expanded_w > 200, f"运行过程应能重新展开: {expanded_w}"
        # 生成完成后自动打开作品预览
        page.wait_for_selector("#btPreview .bt-preview-img", timeout=4000)
        assert "雪谷小镇清晨" in page.inner_text("#btPreview"), "生成完成后应自动显示新作品预览"
        assert page.evaluate("() => (window.__forge.openedPaths || []).every(p => !p.includes('3d-test-new'))"), "生成完成不应自动打开外部文件"
        shot(page, "27b-工具库-Blender渲染预览")
        page.click('#btPreview [data-act="closePreview"]')
        page.wait_for_function("() => document.querySelectorAll('.bt-history-list .vt-history-item').length >= 2", timeout=2000)
        first_row = page.inner_text(".bt-history-list .vt-history-item")
        assert "雪谷小镇清晨" in first_row, f"新作品应排在作品记录最前: {first_row}"
        assert page.query_selector(".bt-history-list .vt-history-item.highlight") is not None, "新作品对应记录应高亮"
        # 生成失败：错误信息可读，且页面不崩
        page.fill("#btInput", "fail 场景")
        page.click("#btGenerateBtn")
        page.wait_for_function("() => document.querySelector('.bt-dock .vt-banner.error')?.textContent.includes('测试错误')", timeout=3000)
        assert page.evaluate("() => !window.__blenderWorks.some(w => String(w.prompt || '').includes('fail 场景'))"), "生成失败不应写入作品记录"
        assert page.is_enabled("#btGenerateBtn"), "失败后生成按钮应恢复可用"
        assert "生成失败" in page.inner_text("#btProcessLog"), "生成失败时运行过程应保留并标明失败"
        # 动画参数：时长 / 帧率 / 设备 / 自动绑骨，必须原样传给后端
        page.click('[data-act="setMode"][data-val="video"]')
        page.click('[data-act="setSeconds"][data-val="5"]')
        page.click('[data-act="setFps"][data-val="60"]')
        page.click('[data-act="setDevice"][data-val="gpu"]')
        page.check("#btRig")
        assert "5s · 300 帧 @ 60fps" in page.inner_text("#btDock"), "动画参数摘要应随选项更新"
        page.fill("#btInput", "测试动画参数传递")
        page.click("#btGenerateBtn")
        page.wait_for_function("() => window.__blenderGenerateArgs && window.__blenderGenerateArgs.prompt === '测试动画参数传递'", timeout=2000)
        anim_args = page.evaluate("() => window.__blenderGenerateArgs")
        assert (anim_args["seconds"], anim_args["fps"], anim_args["device"], anim_args["rig"]) == (5, 60, "gpu", True), f"动画参数应传给后端: {anim_args}"
        page.wait_for_selector("#btPreview .bt-preview-img", timeout=4000)
        page.click('#btPreview [data-act="closePreview"]')
        # 白模 vs 渲染风格：勾选后自动切到 9:16 竖屏 8 秒 24fps，并把 style 传给后端
        page.uncheck("#btRig")
        page.check("#btClay")
        clay_state = page.evaluate("""() => ({
          mode: document.querySelector('[data-act="setMode"].on')?.dataset.val,
          aspect: document.querySelector('[data-act="setAspect"].on')?.dataset.val,
          seconds: document.querySelector('[data-act="setSeconds"].on')?.dataset.val,
          fps: document.querySelector('[data-act="setFps"].on')?.dataset.val,
          hint: document.querySelector('.bt-short-hint')?.textContent || '',
        })""")
        assert clay_state["mode"] == "video" and clay_state["aspect"] == "9:16", clay_state
        assert clay_state["seconds"] == "8" and clay_state["fps"] == "24", clay_state
        assert "白模 2.5s" in clay_state["hint"], clay_state
        page.fill("#btInput", "白模对比测试")
        page.click("#btGenerateBtn")
        page.wait_for_function("() => window.__blenderGenerateArgs && window.__blenderGenerateArgs.prompt === '白模对比测试'", timeout=2000)
        clay_args = page.evaluate("() => window.__blenderGenerateArgs")
        assert clay_args["style"] == "clay_compare" and clay_args["seconds"] == 8 and clay_args["fps"] == 24 and clay_args["aspect"] == "9:16", f"白模对比参数应传给后端: {clay_args}"
        page.wait_for_selector("#btPreview .bt-preview-img", timeout=4000)
        page.click('#btPreview [data-act="closePreview"]')
        # 直接写 bpy（精细建模）：可与白模对比同时开启
        page.check("#btDirect")
        assert "直接 bpy" in page.inner_text(".bt-short-hint"), "应显示直接 bpy 提示"
        page.fill("#btInput", "直接 bpy 测试")
        page.click("#btGenerateBtn")
        page.wait_for_function("() => window.__blenderGenerateArgs && window.__blenderGenerateArgs.prompt === '直接 bpy 测试'", timeout=2000)
        direct_args = page.evaluate("() => window.__blenderGenerateArgs")
        assert direct_args["direct"] is True and direct_args["style"] == "clay_compare", f"直接 bpy 与白模对比应同时传给后端: {direct_args}"
        page.wait_for_selector("#btPreview .bt-preview-img", timeout=4000)
        page.click('#btPreview [data-act="closePreview"]')
        page.click("#btBack")
        page.wait_for_function("() => !document.querySelector('#btPage') && !!document.querySelector('.toolbox-page')", timeout=2000)

        # ---- 第三个工具：UP 主作品解析 ----
        tbox3 = page.evaluate("""() => {
          const b = document.getElementById('toolboxCreator');
          return { has: !!b, name: b?.querySelector('.toolbox-name').textContent.trim(), desc: b?.querySelector('.toolbox-desc').textContent.trim() };
        }""")
        assert tbox3["has"] and "UP 主作品解析" in tbox3["name"], tbox3
        page.click("#toolboxCreator")
        page.wait_for_selector("#ctPage", timeout=2000)
        assert page.query_selector(".vt-modal") is None, "UP 主解析不应以弹窗打开"
        assert page.evaluate("() => getComputedStyle(document.querySelector('.main .topbar')).display === 'none'")
        page.wait_for_function("() => document.querySelectorAll('#ctHistory .vt-history-item').length >= 1", timeout=2000)
        assert page.query_selector("#ctProcessPanel") is None, "空闲时 UP 主解析运行过程应默认隐藏"
        assert "Claude CLI" in page.inner_text("#ctDock .vt-engines")
        assert "主页解析可用" not in page.inner_text("#ctDock .vt-engines"), "未安装 CLI 时不应显示主页解析可用"
        page.click('[data-act="ctLogin"]')
        page.wait_for_selector(".ct-login-overlay", timeout=2000)
        assert "扫码登录" in page.inner_text(".ct-login-overlay")
        # 未安装时：可以一键安装，打开扫码窗口先禁用
        assert page.is_visible(".ct-login-overlay [data-install]"), "未安装 CLI 时应显示一键安装环境"
        assert page.is_disabled(".ct-login-overlay [data-open]"), "未安装 CLI 时打开扫码窗口应禁用"
        # 底部两个按钮必须同高同宽
        foot_sizes = page.evaluate("""() => [...document.querySelectorAll('.ct-login-overlay .modal-foot .btn')]
          .map((b) => { const r = b.getBoundingClientRect(); return [Math.round(r.width), Math.round(r.height)]; })""")
        assert len(foot_sizes) == 2 and foot_sizes[0] == foot_sizes[1], f"底部按钮尺寸应一致: {foot_sizes}"
        page.click(".ct-login-overlay [data-install]")
        page.wait_for_function("() => !!window.__creatorInstallCalled && !document.querySelector('.ct-login-overlay [data-open]')?.disabled", timeout=3000)
        log_text = page.inner_text("#ctLoginLog")
        assert "pip install" in log_text and "douyin-ingest setup --profile core" in log_text, f"安装日志应实时回显: {log_text}"
        assert page.is_hidden(".ct-login-overlay #ctLoginInstall"), "安装完成后不再显示一键安装"
        assert "抖音待登录" in page.inner_text("#ctDock .vt-engines"), "安装后状态栏应变为待登录"
        page.click(".ct-login-overlay [data-open]")
        page.wait_for_function("() => !!window.__creatorLoginOpened && document.querySelector('#ctLoginStatus')?.textContent.includes('已打开抖音登录窗口')", timeout=2000)
        page.click(".ct-login-overlay [data-done]")
        page.wait_for_function("() => !document.querySelector('.ct-login-overlay')", timeout=2000)
        page.wait_for_function("() => document.querySelector('#ctDock .vt-engines')?.textContent.includes('主页解析可用')", timeout=2000)
        page.click('[data-act="ctOpenReport"]')
        page.wait_for_selector("#ctDetail .vt-md", timeout=2000)
        assert "整体定位" in page.inner_text("#ctDetail .vt-md")
        assert page.evaluate("() => document.querySelectorAll('#ctDetail .vt-md img').length === 0"), "报告 Markdown 必须转义 HTML"
        page.click('[data-act="ctBack"]')
        page.wait_for_selector("#ctHistory", timeout=2000)
        page.click('[data-act="ctSample"]')
        sample = page.input_value("#ctInput")
        assert sample.count("https://") == 3, "示例应填入多条作品链接"
        page.click("#ctAnalyzeBtn")
        page.wait_for_function("() => window.__creatorAnalyzeArgs && window.__creatorAnalyzeArgs.inputs.length === 3", timeout=2000)
        page.wait_for_function("() => !!document.querySelector('#ctProcessLog .bt-process-line') && !!document.querySelector('#ctSplit .bt-process-panel')", timeout=2000)
        page.wait_for_selector("#ctDetail .vt-md", timeout=3000)
        assert "测试创作者" in page.inner_text("#ctDetail .vt-md"), "归纳完成应直接打开创作者画像"
        shot(page, "27e-工具库-UP主作品解析")
        page.click("#ctBackBtn")
        page.wait_for_function("() => !!document.querySelector('.toolbox-page')", timeout=2000)

        # ---- 第四个工具：Sculta 3D 工坊 ----
        tbox4 = page.evaluate("""() => {
          const b = document.getElementById('toolboxSculta');
          return { has: !!b, name: b?.querySelector('.toolbox-name').textContent.trim(), desc: b?.querySelector('.toolbox-desc').textContent.trim() };
        }""")
        assert tbox4["has"] and "Sculta 3D 工坊" in tbox4["name"], tbox4
        assert "BoneDry" in tbox4["desc"] and "Jolteon" in tbox4["desc"], tbox4
        page.click("#toolboxSculta")
        page.wait_for_selector("#scPage", timeout=2000)
        page.wait_for_function("() => document.querySelector('#scDock .vt-engines')?.textContent.includes('Sculta') && !document.querySelector('#scDock .vt-engines .spinner')", timeout=2000)
        assert page.query_selector("#scProcessPanel") is None, "空闲时 Sculta 运行过程应默认隐藏"
        assert "0.4.7" not in page.inner_text("#scDock .vt-engines"), "未安装时 chip 不应显示版本"
        assert page.is_visible('[data-act="scInstall"]'), "缺少引擎时应显示一键安装环境"
        assert page.is_disabled("#scGenerateBtn"), "环境未就绪时生成按钮应禁用"
        page.fill("#scInput", "一个带安装孔的法兰盘")
        assert page.is_disabled("#scGenerateBtn"), "缺少引擎时即使有输入也禁用生成"
        page.click('[data-act="scInstall"]')
        page.wait_for_function("() => document.querySelector('#scProcessLog')?.textContent.includes('cargo build --release --bin jolteon')", timeout=2000)
        page.wait_for_function("() => !!window.__scultaInstalled && !document.querySelector('[data-act=\"scInstall\"]')", timeout=3000)
        assert "Sculta · 0.4.7" in page.inner_text("#scDock .vt-engines")
        assert "BoneDry · 0.2.0" in page.inner_text("#scDock .vt-engines")
        assert "Jolteon · 0.1.0" in page.inner_text("#scDock .vt-engines")
        assert page.query_selector("#scProcessPanel") is None, "任务完成后运行过程应自动隐藏"
        assert page.is_enabled("#scGenerateBtn"), "环境装好后生成按钮应可用"
        assert page.is_checked("#scAnimate") and page.is_checked("#scRender"), "默认勾选 BoneDry 与 Jolteon"
        # ---- 后台运行浮窗：切走后自动收起 → 悬停展开列表 / 可拖拽 / 点击打开并续上进度 ----
        page.evaluate("() => { window.__scultaHold = true; }")
        page.check("#scStyle")
        page.click("#scGenerateBtn")
        page.wait_for_function("() => document.querySelector('#scProcessLog')?.textContent.includes('阶段 1/3')", timeout=2000)
        sc_log_text = page.inner_text("#scProcessLog")
        assert "Jolteon 渲染完成" in sc_log_text, f"运行过程应实时显示全部阶段: {sc_log_text}"
        # 运行过程支持收起 / 展开
        page.click('#scProcessPanel [data-act="scToggleProcess"]')
        page.wait_for_selector(".bt-process-panel.collapsed", timeout=2000)
        page.click('#scProcessPanel .bt-process-expand')
        page.wait_for_selector("#scProcessLog", timeout=2000)
        page.click("#scBack")
        page.wait_for_function("() => !!document.querySelector('.toolbox-page')", timeout=2000)
        page.wait_for_selector("#bgDock.show", timeout=3000)
        assert page.inner_text("#bgDock .bg-dock-count").strip() == "1", "切走后后台浮窗应显示 1 个运行中任务"
        # 悬停浮窗：上方展开后台列表
        page.hover("#bgDockPill")
        page.wait_for_selector("#bgDock.show-list .bg-dock-item", timeout=2000)
        dock_text = page.inner_text("#bgDockList")
        assert "Sculta 3D 工坊" in dock_text and "运行中 1" in dock_text, dock_text
        # 浮窗可拖拽：按住拖动后位置改变
        pill_box = page.locator("#bgDockPill").bounding_box()
        page.mouse.move(pill_box["x"] + pill_box["width"] / 2, pill_box["y"] + pill_box["height"] / 2)
        page.mouse.down()
        page.mouse.move(pill_box["x"] + pill_box["width"] / 2 - 160, pill_box["y"] + pill_box["height"] / 2 - 90, steps=6)
        page.mouse.up()
        moved_box = page.locator("#bgDockPill").bounding_box()
        assert abs(moved_box["x"] - pill_box["x"]) > 60 and abs(moved_box["y"] - pill_box["y"]) > 40, f"浮窗应可拖拽: {pill_box} -> {moved_box}"
        # 拖动时关闭列表，且记录的位置必须是浮窗本体坐标（不能把列表宽高算进去）
        assert page.evaluate("() => !document.querySelector('#bgDock')?.classList.contains('show-list')"), "拖动时应关闭后台列表"
        saved_pos = page.evaluate("() => JSON.parse(localStorage.getItem('forge.bgDock.pos') || 'null')")
        assert saved_pos and abs(saved_pos["left"] - moved_box["x"]) <= 3 and abs(saved_pos["top"] - moved_box["y"]) <= 3, f"记录的浮窗坐标应等于浮窗位置: {saved_pos} vs {moved_box}"
        # 把鼠标移开再重新悬停展开：浮窗本体不应被列表顶得移位
        page.mouse.move(10, 10)
        page.hover("#bgDockPill")
        page.wait_for_selector("#bgDock.show-list .bg-dock-item", timeout=2000)
        hover_box = page.locator("#bgDockPill").bounding_box()
        assert abs(hover_box["x"] - moved_box["x"]) <= 2 and abs(hover_box["y"] - moved_box["y"]) <= 2, f"展开列表不应移动浮窗: {moved_box} -> {hover_box}"
        # 点击后台列表条目：打开对应工具并接上正在运行的任务
        page.click("#bgDock .bg-dock-item")
        page.wait_for_selector("#scPage", timeout=2000)
        assert page.evaluate("() => document.querySelector('#scGenerateBtn')?.textContent.includes('生成中')"), "重新打开后应仍显示运行中"
        page.wait_for_function("() => !document.querySelector('#bgDock')?.classList.contains('show')", timeout=2000)
        page.evaluate("() => { window.__scultaRelease(); }")
        page.wait_for_selector("#scDetail .bt-preview-img", timeout=3000)
        assert page.input_value("#scInput") == "", "生成完成后输入框应清空"
        gen_args = page.evaluate("() => window.__scultaGenerateArgs")
        assert gen_args["animate"] is True and gen_args["render"] is True and gen_args["style"] == "clay_compare" and gen_args["prompt"] == "一个带安装孔的法兰盘", gen_args
        assert page.query_selector("#scProcessPanel") is None, "生成完成后运行过程应自动隐藏"
        assert page.evaluate("() => document.querySelectorAll('#scDetail .sc-tabs .bt-seg-btn').length === 6"), "详情应有渲染 / 动画 / 白模 / 对比视频 / 四视图 / 蓝图 6 个页签"
        page.click('#scDetail [data-act="scTab"][data-kind="clay"]')
        page.wait_for_function("() => document.querySelector('#scDetail [data-act=\"scTab\"].on')?.dataset.kind === 'clay'", timeout=2000)
        page.click('#scDetail [data-act="scTab"][data-kind="compare"]')
        page.wait_for_function("() => document.querySelector('#scDetail [data-act=\"scTab\"].on')?.dataset.kind === 'compare'", timeout=2000)
        page.click('#scDetail [data-act="scTab"][data-kind="blueprint"]')
        page.wait_for_function("() => document.querySelector('#scDetail [data-act=\"scTab\"].on')?.dataset.kind === 'blueprint'", timeout=2000)
        shot(page, "27f-工具库-Sculta3D工坊")
        page.click('[data-act="scBackHistory"]')
        page.wait_for_function("() => document.querySelectorAll('#scHistory .vt-history-item').length === 1", timeout=2000)
        assert "带安装孔的法兰盘" in page.inner_text("#scHistory .vt-history-item")
        page.click("#scBack")
        page.wait_for_function("() => !!document.querySelector('.toolbox-page')", timeout=2000)

        # ---- 第五个工具：技能 / 工具嗅探 ----
        tbox5 = page.evaluate("""() => {
          const b = document.getElementById('toolboxRadar');
          return { has: !!b, name: b?.querySelector('.toolbox-name').textContent.trim(), desc: b?.querySelector('.toolbox-desc').textContent.trim() };
        }""")
        assert tbox5["has"] and "嗅探" in tbox5["name"], tbox5
        assert "find-skills" in tbox5["desc"], tbox5
        page.click("#toolboxRadar")
        page.wait_for_selector("#rdPage", timeout=2000)
        page.wait_for_function("() => document.querySelector('#rdDock .vt-engines')?.textContent.includes('npx') && !document.querySelector('#rdDock .vt-engines .spinner')", timeout=2000)
        assert page.query_selector("#rdProcessPanel") is None, "空闲时嗅探运行过程应默认隐藏"
        assert page.is_disabled("#rdRunBtn"), "未输入主题时嗅探按钮应禁用"
        page.fill("#rdInput", "PDF 处理")
        assert page.is_enabled("#rdRunBtn")
        page.click("#rdRunBtn")
        page.wait_for_function("() => document.querySelector('#rdProcessLog')?.textContent.includes('调用工具')", timeout=2000)
        assert "find-skills" in page.inner_text("#rdProcessLog"), "运行过程应实时显示搜索步骤"
        page.click('#rdProcessPanel [data-act="rdToggleProcess"]')
        page.wait_for_selector(".bt-process-panel.collapsed", timeout=2000)
        page.click('#rdProcessPanel .bt-process-expand')
        page.wait_for_selector("#rdProcessLog", timeout=2000)
        page.wait_for_selector("#rdDetail .vt-md", timeout=3000)
        assert "示例结论" in page.inner_text("#rdDetail .vt-md"), "嗅探完成后应展示报告"
        assert page.query_selector("#rdProcessPanel") is None, "嗅探完成后运行过程应自动隐藏"
        assert page.input_value("#rdInput") == "", "嗅探完成后主题输入框应清空"
        rd_args = page.evaluate("() => window.__radarSearchArgs")
        assert rd_args["query"] == "PDF 处理", rd_args
        shot(page, "27g-工具库-技能工具嗅探")
        page.click('#rdDetail [data-act="rdBackHistory"]')
        page.wait_for_function("() => document.querySelectorAll('#rdHistory .vt-history-item').length === 1", timeout=2000)
        assert "PDF 处理" in page.inner_text("#rdHistory .vt-history-item")
        # 历史列表点「查看报告」应重新读取并展示报告（此前 report_path 字段名写错导致无反应）
        page.click('#rdHistory [data-act="rdOpenReportItem"]')
        page.wait_for_selector("#rdDetail .vt-md", timeout=2000)
        assert "示例结论" in page.inner_text("#rdDetail .vt-md"), "嗅探历史查看报告应正常打开"
        page.click('#rdDetail [data-act="rdBackHistory"]')
        page.wait_for_selector("#rdHistory", timeout=2000)
        page.click("#rdBack")
        page.wait_for_function("() => !!document.querySelector('.toolbox-page')", timeout=2000)
        page.click("#toolboxBack")
        page.wait_for_function("() => !document.querySelector('.toolbox-page') && !document.querySelector('.main').classList.contains('toolbox-main')", timeout=2000)
        assert page.evaluate("() => getComputedStyle(document.querySelector('.main .topbar')).display !== 'none'"), "返回后应恢复项目顶栏"
        # 项目后台任务：其他项目在跑原型时，浮窗列表显示并可点击切回对应项目页签
        page.evaluate("""() => {
          window.__busyTasks = [{ id: 88, kind: "prototype", label: "修改原型", project: "/Users/demo/Projects/tool", secs: 12 }];
        }""")
        page.wait_for_function("() => document.querySelector('#bgDock')?.classList.contains('show') && document.querySelector('#bgDock .bg-dock-item')?.textContent.includes('修改原型')", timeout=3000)
        page.hover("#bgDock")
        page.wait_for_selector("#bgDock.show-list .bg-dock-item", timeout=2000)
        page.click("#bgDock .bg-dock-item")
        page.wait_for_function("() => document.querySelector('.t-title')?.textContent.includes('示例工具') && document.querySelector('.tab[data-tab=\"proto\"]')?.classList.contains('active')", timeout=3000)
        page.evaluate("() => { window.__busyTasks = []; }")
        page.wait_for_function("() => !document.querySelector('#bgDock')?.classList.contains('show')", timeout=3000)
        # 未查看的后台任务完成后保留为「已完成」，点开后才消失
        page.evaluate("""() => {
          window.__busyTasks = [{ id: 89, kind: "chat", label: "对话：后台完成测试", project: "/Users/demo/Projects/shop", secs: 3 }];
        }""")
        page.wait_for_function("() => document.querySelector('#bgDock')?.classList.contains('show') && document.querySelector('#bgDock .bg-dock-item')?.textContent.includes('对话：后台完成测试')", timeout=3000)
        page.evaluate("() => { window.__busyTasks = []; }")
        page.wait_for_function("() => document.querySelector('#bgDock .bg-dock-item.done')?.textContent.includes('已完成') && document.querySelector('#bgDockPill')?.textContent.includes('已完成')", timeout=3000)
        assert page.evaluate("() => document.querySelector('#bgDock')?.classList.contains('show')"), "未查看的任务完成后浮窗应继续显示"
        page.hover("#bgDock")
        page.wait_for_selector("#bgDock.show-list .bg-dock-item.done", timeout=2000)
        page.click("#bgDock .bg-dock-item.done")
        page.wait_for_function("() => document.querySelector('.t-title')?.textContent.includes('示例商城') && document.querySelector('.tab[data-tab=\"chat\"]')?.classList.contains('active')", timeout=3000)
        page.wait_for_function("() => !document.querySelector('#bgDock')?.classList.contains('show')", timeout=3000)
        page.click("#sideRepo")
        page.wait_for_function("() => (window.__forge.opened || []).includes('https://github.com/ysanyu/forge-ai-workbench')", timeout=2000)
        shot(page, "27-侧栏-操作行工具库与版本页脚")

        # 项目列表分类归档：按项目类型分组、手风琴展开收起、分类独立置顶与拖拽排序（偏好持久化）
        ctx = browser.new_context(viewport={"width": 1360, "height": 860}, device_scale_factor=2)
        gp = ctx.new_page()
        gp.on("pageerror", lambda e: errors.append(str(e)))
        gp.add_init_script(STUB)
        gp.add_init_script("""(() => {
          try {
            const mk = (name, kind, i) => ({
              name, kind, frontend: kind === "minigame" ? "phaser" : "react",
              ui: kind === "minigame" ? "none" : "antd", backend: "none", database: "",
              description: "", session_id: "", created_at: `2026-12-0${i}T10:00:00Z`,
              path: `/Users/demo/Projects/${name}`, tapd_workspace_id: "", tapd_workspace_name: "", pinned: false,
            });
            localStorage.setItem("__mockProjects", JSON.stringify([
              mk("商城PC", "pc", 1), mk("商城App", "mobile", 2), mk("小程序A", "miniprogram", 3),
              mk("UApp", "uniapp", 4), mk("小游戏A", "minigame", 5), mk("工具PC", "pc", 6),
            ]));
          } catch (e) {}
        })();""")
        gp.goto(url)
        gp.wait_for_selector(".project-group", timeout=5000)
        group_kinds = lambda: gp.eval_on_selector_all(".project-group", "els => els.map(e => e.dataset.kind)")
        assert group_kinds() == ["pc", "mobile", "miniprogram", "uniapp", "minigame"], f"分类分组顺序不对: {group_kinds()}"
        assert gp.eval_on_selector_all('.project-group[data-kind="pc"] .project-row', "els => els.length") == 2, "PC 分类应包含两个项目"
        assert "2" in gp.inner_text('.project-group[data-kind="pc"] .pgroup-count')
        assert gp.query_selector('#toolLibBtn') is not None
        shot(gp, "28-项目分类-手风琴分组")

        # 手风琴展开 / 收起：点击分类标题收起后项目隐藏，再点恢复；状态写入 localStorage
        gp.click('.project-group[data-kind="mobile"] .project-group-head')
        gp.wait_for_function("""() => {
          const g = document.querySelector('.project-group[data-kind="mobile"]');
          return g && g.classList.contains('collapsed') && g.querySelector('.project-group-body').hidden;
        }""", timeout=2000)
        prefs = gp.evaluate("JSON.parse(localStorage.getItem('forge.projectGroups.v1') || '{}')")
        assert "mobile" in prefs.get("collapsed", []), prefs
        assert gp.eval_on_selector('.project-group[data-kind="mobile"] .pgroup-count', "el => el.textContent.trim()") == "1"
        shot(gp, "28b-项目分类-收起状态")
        gp.click('.project-group[data-kind="mobile"] .project-group-head')
        gp.wait_for_function("() => !document.querySelector('.project-group[data-kind=\"mobile\"]').classList.contains('collapsed')", timeout=2000)
        assert not gp.eval_on_selector('.project-group[data-kind="mobile"] .project-group-body', "el => el.hidden")

        # 分类置顶：置顶 uniapp、再置顶 pc，最近置顶的排在置顶区最前
        gp.click('.project-group[data-kind="uniapp"] .pgroup-pin')
        gp.wait_for_function("() => document.querySelector('.project-group')?.dataset.kind === 'uniapp'", timeout=2000)
        gp.click('.project-group[data-kind="pc"] .pgroup-pin')
        gp.wait_for_function("() => document.querySelector('.project-group')?.dataset.kind === 'pc'", timeout=2000)
        assert group_kinds() == ["pc", "uniapp", "mobile", "miniprogram", "minigame"], f"置顶分类应排在前面: {group_kinds()}"
        assert gp.evaluate("""() => {
          const g = document.querySelector('.project-group[data-kind="pc"]');
          return g.classList.contains('pinned') && g.querySelector('.pgroup-pin').classList.contains('on');
        }""")
        assert "置顶" in gp.get_attribute('.project-group[data-kind="pc"] .pgroup-pin', "title")
        shot(gp, "28c-项目分类-独立置顶")

        def drag_group_handle(src_kind, dst_kind, pinned=False):
            src = gp.eval_on_selector(
                f'.project-group[data-kind="{src_kind}"] .pgroup-drag',
                "el => { const r = el.getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; }",
            )
            dst = gp.eval_on_selector(
                f'.project-group[data-kind="{dst_kind}"] .project-group-head',
                "el => { const r = el.getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; }",
            )
            gp.mouse.move(src["x"], src["y"])
            gp.mouse.down()
            gp.mouse.move(src["x"], dst["y"] - 5, steps=10)
            gp.mouse.up()
            gp.wait_for_timeout(120)

        # 置顶区内部拖拽：uniapp 拖到 pc 前
        drag_group_handle("uniapp", "pc")
        assert group_kinds() == ["uniapp", "pc", "mobile", "miniprogram", "minigame"], f"置顶区拖拽排序不对: {group_kinds()}"
        # 取消置顶 uniapp 后仍在非置顶区最前；再把 minigame 拖到 mobile 前（非置顶区内部拖拽）
        gp.click('.project-group[data-kind="uniapp"] .pgroup-pin')
        gp.wait_for_function("() => document.querySelector('.project-group')?.dataset.kind === 'pc'", timeout=2000)
        assert group_kinds() == ["pc", "uniapp", "mobile", "miniprogram", "minigame"], f"取消置顶后顺序不对: {group_kinds()}"
        drag_group_handle("minigame", "mobile")
        assert group_kinds() == ["pc", "uniapp", "minigame", "mobile", "miniprogram"], f"分类拖拽排序不对: {group_kinds()}"
        prefs = gp.evaluate("JSON.parse(localStorage.getItem('forge.projectGroups.v1') || '{}')")
        assert prefs.get("pinned") == ["pc"], prefs
        assert prefs.get("order", [])[:5] == ["pc", "uniapp", "minigame", "mobile", "miniprogram"], prefs
        shot(gp, "28d-项目分类-拖拽排序")

        # 刷新后分类顺序 / 置顶仍保留
        gp.reload()
        gp.wait_for_selector(".project-group", timeout=5000)
        assert group_kinds() == ["pc", "uniapp", "minigame", "mobile", "miniprogram"], f"刷新后分类偏好应保留: {group_kinds()}"
        ctx.close()
        print("  · 侧栏: 新建/导入同行 3:2、工具库与版本/GitHub/作者页脚；工具库首个提效工具「短视频解析导出」可解析并自动导出、仅显示进度、导出记录高亮、保存 Key 并提示错误；多任务解析 loading / 后台继续 / 各自过程视图 / 完成通知、报告复制路径；项目列表按类型分类手风琴，分类独立置顶与拖拽排序并持久化；第二个工具「Blender 3D 渲染」环境检测 / 作品记录与预览 / 示例与参数切换 / 左右等分运行过程与自动滚动最新 / 向右收起与展开 / 完成预览 / 失败记录与提示正常")

        # 自升级新增能力 UI：任务中心可打开、对话头部 / 验收卡片 / 速览卡 / 设计预设 / 审查面板样式完整
        np = extra_page()
        np.evaluate("""() => {
          window.__taskList = [
            { id: "t-run", seq: 3, kind: "blender", label: "渲染台灯白模对比", project: "", status: "running", stage: "正在渲染第 2/4 帧", progress: 42, startedAt: Date.now() - 8000, updatedAt: Date.now(), progressLabel: "渲染中" },
            { id: "t-fail", seq: 2, kind: "sculta", label: "Sculta 建模", project: "", status: "failed", stage: "失败", startedAt: Date.now() - 30000, durationMs: 21000, error: { code: "missing_dependency", title: "缺少依赖", message: "未检测到 Sculta CLI", suggestion: "点「打开工具」安装 Sculta 引擎后再重试", retryable: true }, retry: { command: "sculta_generate", args: { prompt: "台灯" } } },
            { id: "t-done", seq: 1, kind: "video", label: "短视频解析导出", project: "", status: "done", stage: "已完成", summary: "导出 1 个视频到 Downloads/ForgeVideos", startedAt: Date.now() - 60000, durationMs: 12000 },
          ];
        }""")
        np.click(".project-item")
        np.wait_for_selector("#chatHead", timeout=4000)
        np.wait_for_timeout(500)
        chat_style = np.evaluate("""() => {
          const head = document.querySelector('#chatHead');
          const cs = head ? getComputedStyle(head) : null;
          const r = head?.getBoundingClientRect();
          const actions = document.querySelector('.chat-head-actions');
          const brief = document.querySelector('#ctxBriefMini');
          return {
            display: cs?.display, height: r?.height || 0,
            actions: actions ? actions.children.length : 0,
            budget: !!document.querySelector('#ctxBudget .ctxbar-track'),
            briefShown: brief ? !brief.hidden : false,
            briefDisplay: brief ? getComputedStyle(brief).display : '',
            overflowX: head ? head.scrollWidth > head.clientWidth + 1 : false,
          };
        }""")
        assert chat_style["display"] == "flex" and chat_style["actions"] >= 3 and chat_style["budget"], f"对话头部应样式化且包含预算与操作按钮: {chat_style}"
        assert chat_style["briefShown"] and chat_style["briefDisplay"] in ("flex", "block"), f"项目速览条应显示: {chat_style}"
        assert not chat_style["overflowX"], f"对话头部不应横向溢出: {chat_style}"
        # 验收卡片：样式化 + 可展开，不挤爆布局
        np.click("#chatVerifyBtn")
        np.wait_for_selector(".chat-verify-card .acc-card", timeout=3000)
        acc_style = np.evaluate("""() => {
          const card = document.querySelector('.acc-card');
          const verdict = document.querySelector('.acc-verdict');
          const r = card.getBoundingClientRect();
          return { w: r.width, h: r.height, border: getComputedStyle(card).borderRadius, verdictOk: !!verdict && verdict.classList.contains('pass'), checks: document.querySelectorAll('.acc-check').length };
        }""")
        assert acc_style["checks"] == 3 and acc_style["verdictOk"], f"验收卡片应展示三项结果: {acc_style}"
        assert acc_style["w"] > 300 and acc_style["border"] != "0px", f"验收卡片应有样式宽度与圆角: {acc_style}"
        shot(np, "30-对话-预算与验收卡片")
        # 速览卡弹窗
        np.click("#" + "chatBriefBtn")
        np.wait_for_selector(".brief-overlay .brief-toolbar", timeout=3000)
        brief_style = np.evaluate("""() => {
          const ed = document.querySelector('#briefEditor');
          const r = ed.getBoundingClientRect();
          return { w: r.width, h: r.height, bg: getComputedStyle(ed).backgroundColor, toolbar: !!document.querySelector('.brief-toolbar') };
        }""")
        assert brief_style["w"] > 400 and brief_style["h"] >= 200 and brief_style["toolbar"], f"速览卡弹窗应有完整样式: {brief_style}"
        np.wait_for_timeout(250)
        shot(np, "31-项目速览卡")
        np.click("#briefCancel")
        np.wait_for_function("() => !document.querySelector('.brief-overlay')", timeout=2000)
        # 任务中心：右侧主页面（不是弹窗/抽屉），可打开、显示工具任务分类与自升级面板，返回正常
        np.click("#tcRefresh") if np.query_selector("#tcRefresh") else None
        np.click("#taskCenterBtn")
        np.wait_for_selector(".tc-page", timeout=3000)
        np.wait_for_timeout(450)
        task_style = np.evaluate("""() => {
          const page = document.querySelector('.tc-page');
          const r = page.getBoundingClientRect();
          const tabs = [...document.querySelectorAll('.tc-ftab')].map(e => e.textContent.replace(/\\s+/g, ' ').trim());
          return {
            w: Math.round(r.width), h: Math.round(r.height), viewport: window.innerWidth,
            drawer: !!document.querySelector('#taskDrawer'),
            hasSelfUp: !!document.querySelector('.tc-selfup #setSelfUpgrade'),
            tabs,
            text: page.innerText.slice(0, 300),
          };
        }""")
        assert not task_style["drawer"] and task_style["hasSelfUp"], f"任务中心应是右侧主页面并包含自升级开关: {task_style}"
        assert task_style["w"] > 700 and task_style["h"] > 400, f"任务中心应占满右侧主区域: {task_style}"
        assert len(task_style["tabs"]) == 3 and "待办" in task_style["tabs"][0] and "已办" in task_style["tabs"][1] and "失败" in task_style["tabs"][2], f"任务中心 tab 不对: {task_style['tabs']}"
        assert "渲染台灯白模对比" in task_style["text"], task_style["text"]
        np.wait_for_timeout(200)
        shot(np, "32-任务中心")
        np.click("#taskCenterBack")
        np.wait_for_function("() => !document.querySelector('.tc-page')", timeout=3000)
        np.wait_for_selector(".project-item", timeout=3000)
        # 原型页：设计规范预设选择器与 UI 审查面板样式
        np.click('.tab[data-tab="proto"]')
        np.wait_for_timeout(700)
        np.wait_for_selector("#protoPresetSel", timeout=4000)
        preset_style = np.evaluate("""() => {
          const sel = document.querySelector('#protoPresetSel');
          const row = document.querySelector('.peb-preset-row');
          const r = sel.getBoundingClientRect();
          return { display: getComputedStyle(row).display, h: r.height, w: r.width, opts: sel.options.length };
        }""")
        assert preset_style["h"] >= 28 and preset_style["opts"] >= 2 and preset_style["display"] == "flex", f"设计规范预设选择器样式异常: {preset_style}"
        # 模拟 UI 审查结果 → 面板应作为浮层展示且样式完整
        np.click("#protoAuditBtn")
        np.wait_for_timeout(250)
        np.evaluate("""() => {
          window.dispatchEvent(new MessageEvent('message', { data: { type: 'forge-ui-audit-result', issues: [{ rule: 'contrast', severity: 'warn', title: '对比度不足', message: '.meta 文本对比度 2.8:1', selector: '.meta', suggestion: '加深文字颜色', rect: { width: 80, height: 16 } }], total: 1, counts: { contrast: 1 } } }));
        }""")
        np.wait_for_selector(".ui-audit-panel", timeout=3000)
        audit_style = np.evaluate("""() => {
          const panel = document.querySelector('.ui-audit-panel');
          const host = document.querySelector('#protoAuditHost');
          const r = panel.getBoundingClientRect();
          return { pos: getComputedStyle(host).position, w: r.width, h: r.height, issues: document.querySelectorAll('.uap-issue').length, text: panel.innerText.slice(0, 180) };
        }""")
        assert audit_style["pos"] == "absolute" and audit_style["w"] >= 300 and audit_style["issues"] == 1, f"UI 审查面板应有完整浮层样式: {audit_style}"
        assert "对比度不足" in audit_style["text"], audit_style["text"]
        shot(np, "33-UI审查面板")
        np.close()
        print("  · 新增 UI: 任务中心可正常打开、对话预算/验收卡片/速览卡/设计规范预设/UI 审查面板样式完整")

        browser.close()

    httpd.shutdown()
    if errors:
        print("\n页面报错：")
        for e in errors:
            print("  ✗", e)
        sys.exit(1)
    print("\n全部通过")


if __name__ == "__main__":
    main()
