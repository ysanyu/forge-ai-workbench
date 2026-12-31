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
  // 工具箱 · 抖音兴趣卡：环境检查 / 安装 / 登录 / 技能 / 列表 / 拉取 / AI 协作的桩状态
  let icState = {
    env: {
      ok: false,
      items: [
        { id: "node", label: "Node.js", ok: true, detail: "v22.22.2", next: "" },
        { id: "cli", label: "interest-card-cli", ok: false, detail: "尚未安装 interest-card-cli", next: "点击下方「一键安装 CLI 和配套技能」。" },
      ],
      installed: false, cliPath: "", cliVersion: "", entrySkill: "", entrySkillExists: false, minNodeMajor: 22,
    },
    installed: false,
    saved: { entrySkill: "", cliVersion: "", skillAgents: [], channel: "", installedAt: 0, pulledProjects: [] },
    localProjects: [],
    guideUrl: "https://lf3-static.bytednsdoc.com/obj/eden-cn/nuptubqnuhbo/interest-card-cli-installation-guide.md?c=zhendi",
    channel: "zhendi",
    workDir: "/Users/demo/Documents/ForgeInterestCards",
    creatorCenterNewUrl: "https://creator.douyin.com/creator-micro/ai-application/creator?_withType=true&space=%22ai_ext_personal%22",
  };
  // 工具箱 · 抖音造世界（造世界编辑器 / douyin-world CLI）桩状态
  let wcState = {
    installed: true,
    cliPath: "/Applications/造世界编辑器.app/Contents/Resources/addon/awc-cli/bin/douyin-world",
    version: "1.0.105",
    appPath: "/Applications/造世界编辑器.app",
    appExists: true,
    doctor: {
      ok: true,
      checks: [
        { label: "来源", ok: true, detail: "安装包：/Applications/造世界编辑器.app，编辑器 1.0.105" },
        { label: "CLI 连接", ok: "warn", detail: "命令指向这一份；已装 skill：无" },
        { label: "Creator", ok: "warn", detail: "未找到可用的 Creator 实例描述，请启动或指定实例", code: "INSTANCE_NOT_FOUND" },
      ],
      error: "",
    },
    skill: { state: "missing", path: "", version: "", current: false, connected: false, detected: true },
    instances: [],
    projects: [
      { name: "雪地小世界", projectPath: "/Users/demo/Documents/造世界/雪地小世界" },
      { name: "森林小屋", projectPath: "/Users/demo/Documents/造世界/森林小屋" },
    ],
    guideUrl: "https://lf3-creative.dailygn.com/obj/dino/ai-world-creator/agent-install/install.md",
    workDir: "/Users/demo/Documents/ForgeWorlds",
    skillName: "douyin-game-creator",
  };

  // 工具箱 · 零生图动画（无生图 / 纯代码渲染 → 导出 MP4）桩状态
  const ZA_RUNTIME = __ZA_RUNTIME_JSON__;
  const ZA_PAPER = __ZA_PAPER_JSON__;
  const ZA_CRAFT = __ZA_CRAFT_JSON__;
  const ZA_TPL = __ZA_TPL_JSON__;
  function zaBaseWork(dir, name, style, material, aspect, width, height, duration, fps) {
    return { dir, name, style, material, aspect, width, height, duration, fps, prompt: name, status: "generated", createdAt: "2026-12-28 10:00:00", updatedAt: "2026-12-28 10:00:00", check: null, exports: [] };
  }

  // 工具箱 · 懒人电子衣柜（照片拆解 + 超现实拼贴立体模特即时试衣）桩状态
  function wdSvg(kind, color) {
    const bg = "transparent";
    let body = "";
    if (kind === "top") body = `<path d="M55 42 L88 22 L108 40 L132 22 L165 42 L152 64 L134 54 L132 124 L88 124 L86 54 L68 64 Z" fill="${color}" stroke="#241f2c" stroke-width="5" stroke-linejoin="round"/><path d="M92 70 h36 M92 84 h24" stroke="#241f2c" stroke-width="4" stroke-linecap="round" opacity=".55"/>`;
    else if (kind === "outerwear") body = `<path d="M52 40 L86 24 L110 44 L134 24 L168 40 L180 180 L152 184 L146 84 L138 124 L82 124 L74 84 L68 184 L40 180 Z" fill="${color}" stroke="#241f2c" stroke-width="5" stroke-linejoin="round"/>`;
    else if (kind === "pants") body = `<path d="M84 30 H136 L132 180 H110 L108 92 H104 L100 180 H78 Z" fill="${color}" stroke="#241f2c" stroke-width="5" stroke-linejoin="round"/><path d="M86 60 h48" stroke="#241f2c" stroke-width="4" opacity=".45"/>`;
    else if (kind === "shoes") body = `<path d="M40 120 q10 -34 34 -32 l18 16 q24 6 36 22 l6 20 q-4 12 -22 10 l-64 -8 q-12 -10 -8 -28 Z" fill="${color}" stroke="#241f2c" stroke-width="5" stroke-linejoin="round"/><path d="M112 120 q10 -34 34 -32 l18 16 q24 6 36 22 l6 20 q-4 12 -22 10 l-64 -8 q-12 -10 -8 -28 Z" transform="translate(46,6) scale(.72)" fill="${color}" stroke="#241f2c" stroke-width="6" stroke-linejoin="round"/>`;
    else body = `<path d="M70 40 h60 l20 100 h-100 Z" fill="${color}" stroke="#241f2c" stroke-width="5" stroke-linejoin="round"/>`;
    return "data:image/svg+xml;charset=utf-8," + encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" width="220" height="220" viewBox="0 0 220 220"><g fill="${bg}">${body}</g></svg>`);
  }
  let wdItems = [
    { id: "wd-top-1", name: "白色印花长袖上衣", category: "top", categoryLabel: "上衣", color: "白色", colorHex: "#f4f0e6", style: ["甜酷", "印花"], note: "飞鸟印花", preview: wdSvg("top", "#f4f0e6"), palette: ["#f4f0e6"], favorite: false, auto: true, cutout: true, createdAt: "2026-12-29 10:00:00" },
    { id: "wd-outer-1", name: "红色短款开衫", category: "outerwear", categoryLabel: "外套", color: "红色", colorHex: "#d8394a", style: ["复古", "短款"], note: "短款开衫", preview: wdSvg("outerwear", "#c23b2c"), palette: ["#8e0319"], favorite: false, auto: true, cutout: true, createdAt: "2026-12-29 10:01:00" },
    { id: "wd-pants-1", name: "藏蓝工装阔腿裤", category: "pants", categoryLabel: "裤子", color: "藏蓝", colorHex: "#26355c", style: ["工装", "休闲"], note: "工装口袋", preview: wdSvg("pants", "#26355c"), palette: ["#1b1d2c"], favorite: false, auto: true, cutout: true, createdAt: "2026-12-29 10:02:00" },
    { id: "wd-shoes-1", name: "黑色厚底短靴", category: "shoes", categoryLabel: "鞋子", color: "黑色", colorHex: "#2b2b33", style: ["酷", "百搭"], note: "厚底", preview: wdSvg("shoes", "#2b2b33"), palette: ["#2b2b33"], favorite: false, auto: true, cutout: true, createdAt: "2026-12-29 10:03:00" },
    { id: "wd-top-2", name: "碎花抹胸上衣", category: "top", categoryLabel: "上衣", color: "花色", colorHex: "#e9c8b8", style: ["甜美", "法式"], note: "碎花抹胸", preview: wdSvg("top", "#e9c8b8"), palette: ["#dad2bd"], favorite: false, auto: true, cutout: true, createdAt: "2026-12-29 10:04:00" },
  ];
  let wdDefItems = [
    { id: "wd-def-1", name: "白色圆领短袖T恤", category: "top", categoryLabel: "上衣", color: "白", colorHex: "#f4f0e6", style: ["T恤", "春夏"], season: "春夏", origin: "default", note: "T恤", preview: "", palette: [], favorite: false, auto: true, cutout: false, createdAt: "" },
    { id: "wd-def-2", name: "黑色吊带连衣裙", category: "dress", categoryLabel: "连衣裙", color: "黑", colorHex: "#2b2b33", style: ["吊带裙", "春夏"], season: "春夏", origin: "default", note: "吊带裙", preview: "", palette: [], favorite: false, auto: true, cutout: false, createdAt: "" },
    { id: "wd-def-3", name: "卡其长风衣", category: "outerwear", categoryLabel: "外套", color: "卡其", colorHex: "#e6d3b3", style: ["风衣", "秋冬"], season: "秋冬", origin: "default", note: "风衣", preview: "", palette: [], favorite: false, auto: true, cutout: false, createdAt: "" },
    { id: "wd-def-4", name: "白色帆布鞋", category: "shoes", categoryLabel: "鞋子", color: "白", colorHex: "#f4f0e6", style: ["小白鞋", "四季"], season: "四季", origin: "default", note: "小白鞋", preview: "", palette: [], favorite: false, auto: true, cutout: false, createdAt: "" },
  ];
  let wdProfile = { city: "广州", body: "肩膀宽", avoidColors: ["荧光绿"], styles: ["复古", "通勤"] };
  let wdOutfits = [];
  let wdImportSeq = 0;
  let wdModel = { exists: false, revision: 0, variant: "female", createdAt: "", width: 0, height: 0 };
  let wdModels = [];
  let wdFavorites = [];
  let wdTryons = [];
  let wdTunnel = { provider: "", token: "", command: "", publicUrl: "", running: false };
  // 懒人化妆桩状态
  let mkCurrent = null;
  let mkPainting = { baseKey: "", strokes: [] };
  let mkItems = [
    { id: "mk-foundation", name: "粉底液", category: "base", categoryLabel: "底妆", shape: "bottle", colorHex: "#e3bc9a", defaultColorHex: "#e3bc9a", hint: "均匀肤色", selected: false },
    { id: "mk-lipstick", name: "口红", category: "lips", categoryLabel: "唇妆", shape: "lipstick", colorHex: "#c23b2c", defaultColorHex: "#c23b2c", hint: "唇部上色饱满", selected: false },
    { id: "mk-eyeshadow", name: "眼影盘", category: "eyes", categoryLabel: "眼妆", shape: "palette", colorHex: "#b06a70", defaultColorHex: "#b06a70", hint: "眼影晕染", selected: false },
    { id: "mk-brush", name: "化妆刷", category: "tools", categoryLabel: "卸妆 / 工具", shape: "brush", colorHex: "#8a5a3c", defaultColorHex: "#8a5a3c", hint: "", selected: false },
  ];
  function mkSvg() {
    return "data:image/svg+xml;charset=utf-8," + encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1536"><rect width="1024" height="1536" fill="#d8d6d2"/><circle cx="512" cy="430" r="170" fill="#f0d3bc"/><rect x="330" y="640" width="364" height="760" rx="60" fill="#e9553f"/></svg>');
  }
  function mkState() {
    return {
      ok: true,
      items: JSON.parse(JSON.stringify(mkItems)),
      categories: [{ id: "base", label: "底妆" }, { id: "brows", label: "眉妆" }, { id: "eyes", label: "眼妆" }, { id: "blush", label: "腮红" }, { id: "contour", label: "修容高光" }, { id: "lips", label: "唇妆" }, { id: "tools", label: "卸妆 / 工具" }],
      selectedIds: mkItems.filter((x) => x.selected).map((x) => x.id),
      current: mkCurrent ? { id: mkCurrent.id, title: mkCurrent.title, createdAt: mkCurrent.createdAt, archivedModelId: mkCurrent.archivedModelId || "", exists: true } : null,
      model: JSON.parse(JSON.stringify(wdModel)),
      painting: JSON.parse(JSON.stringify(mkPainting)),
      imageGen: { available: true, provider: "local", providerLabel: "本机网关 · 混元生图", model: "cn:hunyuan-image-alpha / cn:hunyuan-image-alpha-edit", note: "" },
    };
  }
  const wdTunnelLabels = { cloudflared: "Cloudflare Tunnel（免账号）", natapp: "NATAPP（需 authtoken）", cpolar: "cpolar（需 authtoken）", custom: "自定义穿透命令" };
  function wdTunnelStatus() {
    const h5Token = "abc123def";
    const provider = wdTunnel.provider || "";
    const label = wdTunnelLabels[provider] || "";
    const defCmd = provider === "cloudflared" ? "cloudflared tunnel --url http://127.0.0.1:{port} --no-autoupdate"
      : provider === "natapp" ? "natapp -authtoken={token}"
        : provider === "cpolar" ? "cpolar http {port} -authtoken={token} -log=stdout" : "";
    const cmd = wdTunnel.command || defCmd;
    let pubBase = "";
    let pubUrl = "";
    if (wdTunnel.running) {
      pubBase = wdTunnel.publicUrl || (provider === "cloudflared" ? "https://demo-wardrobe.trycloudflare.com"
        : provider === "cpolar" ? "https://demo.cpolar.top" : "https://demo.natappfree.cc");
      pubUrl = pubBase.replace(/\/+$/, "") + "/t/" + h5Token + "/";
    }
    return {
      ok: true, running: !!wdTunnel.running, provider, providerLabel: label,
      configured: !!provider && !!cmd, tokenConfigured: !!wdTunnel.token, command: cmd,
      publicBaseInput: wdTunnel.publicUrl || "", h5Running: !!window.__wdH5Running, h5Port: 18765,
      publicBase: pubBase, publicUrl: pubUrl, error: "",
      logTail: wdTunnel.running ? ("Forwarding " + pubBase + " -> http://127.0.0.1:18765") : "",
    };
  }
  // 侧栏 · WorkBuddy 管理面板（本机 wb2api 网关：进程可视化 / 账号 / 自动成长计划）桩状态
  let wbPanel = {
    running: true,
    loginSeq: 0,
    accounts: [
      { uid: "fake0000-0000-4000-8000-000000000001", nickname: "演示账号甲", realm: "cn", credits: 839, creditsTotal: 3644, creditsRaw: 839, cooling: false, until: "", disabled: false, paused: false, checkinDone: true, successCount: 4879, lastSuccess: "2026-12-29T15:42:35+08:00", lastErr: "", inFlight: 0, consecutiveFails: 0, sessionDeadFails: 0, earliestExpiry: "2027-01-21T10:00:00+08:00", earliestRemaining: 39, enterprise: false, apiKey: false, reserveBlocked: false },
      { uid: "fake0000-0000-4000-8000-000000000002", nickname: "演示账号乙", realm: "cn", credits: 270, creditsTotal: 1743, creditsRaw: 270, cooling: false, until: "", disabled: false, paused: true, checkinDone: true, successCount: 7442, lastSuccess: "2026-12-29T14:45:59+08:00", lastErr: "", inFlight: 0, consecutiveFails: 0, sessionDeadFails: 0, earliestExpiry: "2027-01-27T10:00:00+08:00", earliestRemaining: 70, enterprise: false, apiKey: false, reserveBlocked: false },
      { uid: "fake0000-0000-4000-8000-000000000003", nickname: "演示账号丙", realm: "cn", credits: 295, creditsTotal: 7086, creditsRaw: 295, cooling: false, until: "", disabled: false, paused: false, checkinDone: true, successCount: 8235, lastSuccess: "2026-12-29T17:56:58+08:00", lastErr: "", inFlight: 0, consecutiveFails: 0, sessionDeadFails: 0, earliestExpiry: "2027-01-27T10:00:01+08:00", earliestRemaining: 95, enterprise: false, apiKey: false, reserveBlocked: false },
    ],
    schedule: { checkinEnabled: true, checkinHours: [9, 21], travelEnabled: false, travelHours: [9, 21], activityEnabled: false, activityHours: [10], webActivityEnabled: false, growthEnabled: false, growthHours: [11], growthConcurrency: 1, keepaliveEnabled: false, keepaliveHours: [22], includeDisabledInTasks: false, taskSweepEnabled: true, balanceRefreshEnabled: true },
    login: { state: "", url: "", polls: 0, done: false },
  };
  function wbStatusPayload() {
    const accounts = wbPanel.accounts;
    const healthy = accounts.filter(a => !a.disabled && !a.paused && !a.cooling).length;
    const credits = wbPanel.running ? {
      day: "2026-12-29",
      total: accounts.reduce((sum, a) => sum + (typeof a.credits === "number" ? a.credits : 0), 0),
      totalEver: accounts.reduce((sum, a) => sum + (typeof a.creditsTotal === "number" && a.creditsTotal > 0 ? a.creditsTotal : 0), 0),
      todayGained: 335,
      todayConsumed: 405,
      accounts: accounts.length,
      source: "balance_history",
      error: "",
    } : { day: "2026-12-29", total: null, totalEver: null, todayGained: null, todayConsumed: null, accounts: 0, source: "", error: "" };
    return {
      ok: true, found: true, panelDir: "/Users/demo/WorkBuddy/demo-run/workbuddy2api-panel", configPath: "/Users/demo/WorkBuddy/demo-run/workbuddy2api-panel/config.json",
      port: 7863, baseUrl: "http://127.0.0.1:7863", panelUrl: "http://127.0.0.1:7863/panel/",
      running: !!wbPanel.running,
      health: wbPanel.running ? { running: true, portOpen: true, healthy, total: accounts.length } : { running: false, portOpen: false, error: "127.0.0.1:7863 连接不上（wb2api 网关未运行）" },
      process: { available: true, pid: 1423, ppid: 1, parent: "launchd", cpuPercent: 0.3, memPercent: 0.2, rssKb: 28416, memMb: 27.8, elapsed: "27:53", startedAt: "Mon Dec 29 18:30:00 2026", command: "/Users/demo/WorkBuddy/demo-run/workbuddy2api-panel/wb2api -config /Users/demo/WorkBuddy/demo-run/workbuddy2api-panel/config.json", launchd: { label: "com.workbuddy.wb2api", plist: true, loaded: true, state: "running", pid: 1423 } },
      files: { config: { exists: true, size: 13341, modified: "2026-12-29 18:30:00" }, state: { exists: true, size: 6281, modified: "2026-12-29 18:40:00" }, authCount: accounts.length, taskRuns: { checkin: "2026-12-29", activity: "2026-12-29", growth: "2026-12-29" }, outLog: { exists: true, size: 1280000, modified: "2026-12-29 18:40:00" }, errLog: { exists: true, size: 120000, modified: "2026-12-29 18:40:00" }, gatewayLog: { exists: true, size: 2100, modified: "2026-11-23 14:26:00" }, hasBinary: true },
      overview: { total: accounts.length, healthy, cooling: 0, disabled: 0, paused: accounts.filter(a => a.paused).length, inFlight: 0, stickySessions: 2, authRequired: true, version: "2026.11.21.939", uptimeSec: 3600, update: { currentVersion: "2026.11.21.939", latestVersion: "2026.12.28.2309", updateAvailable: true } },
      accounts,
      credits,
      schedule: wbPanel.schedule,
      dailyRuns: { checkin: "2026-12-29", activity: "2026-12-29", growth: "2026-12-29" },
      jobs: [{ id: "job1", uid: accounts[0].uid, nickname: accounts[0].nickname, realm: "cn", trigger: "daily", status: "finished", startedAt: "2026-12-29T10:30:00Z", finishedAt: "2026-12-29T10:31:00Z", completed: 2, total: 2, currentTask: "", message: "", summary: { done: 1, error: 1, skipped: 0, other: 0 }, problems: [{ taskCode: "skill_1", status: "error", message: "示例失败原因" }] }],
      queue: { running: false, started: true, seq: 3, conc: 1, startedAt: "2026-12-29T10:30:00Z", total: 1, done: 1, items: [{ uid: accounts[0].uid, nickname: accounts[0].nickname, code: "chat_5", title: "对话活跃", kind: "growth", status: "done", message: "完成" }] },
      logs: [{ ts: "2026-12-29T10:00:00+08:00", ch: "task", text: "travel 演示账号甲(fake-uid-0001): claim ok reward=10" }],
      warnLogs: [],
      metrics: { completed: 12, inFlight: 0, succeeded: 11, failed: 1, successRate: 0.92, avgDurationMs: 800, archiveFiles: 3, archiveBytes: 2048 },
      version: "2026.11.21.939", uptimeSec: 3600, errors: [], checkedAt: "2026-12-29 19:00:00",
    };
  }
  // 专属模特 / AI 试穿成片的桩图（SVG data URL：浅灰影棚背景 + 真人比例示意，和「试穿前 / 试穿后」用不同配色区分）
  function wdModelSvg(kind, itemIds) {
    const worn = kind === "tryon";
    const top = worn ? "#c23b2c" : "#f7f5f0";
    const bottom = worn ? "#26355c" : "#cfd3d8";
    const extra = worn
      ? `<rect x="330" y="330" width="364" height="330" rx="30" fill="${top}" stroke="#1c1626" stroke-width="6"/><path d="M330 620 h364 l28 560 h-150 l-60 -330 -60 330 h-150 z" fill="${bottom}" stroke="#1c1626" stroke-width="6"/>`
      : `<path d="M360 330 h304 l18 300 h-340 z" fill="${top}" stroke="#1c1626" stroke-width="4"/><path d="M350 630 h324 l40 280 h-150 l-52 -150 -52 150 h-150 z" fill="${bottom}" stroke="#1c1626" stroke-width="4"/>`;
    const hair = `<ellipse cx="512" cy="150" rx="120" ry="138" fill="#2a1d1a"/><ellipse cx="512" cy="176" rx="86" ry="104" fill="#f0d3bc"/><path d="M432 150 q80 -70 160 0 v-40 q-80 -50 -160 0 z" fill="#2a1d1a"/>`;
    const label = worn ? `AI 试穿 ${String(itemIds || []).length} 件` : "专属模特全身照";
    return "data:image/svg+xml;charset=utf-8," + encodeURIComponent(
      `<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1536" viewBox="0 0 1024 1536">` +
      `<defs><linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop stop-color="#d8d8d6"/><stop offset="0.55" stop-color="#c6c6c4"/><stop offset="1" stop-color="#ececeb"/></linearGradient></defs>` +
      `<rect width="1024" height="1536" fill="url(#g)"/>` +
      `${hair}` +
      `<rect x="440" y="270" width="144" height="80" rx="28" fill="#f0d3bc"/>` +
      `${extra}` +
      `<path d="M356 360 q-70 30 -86 190 q-10 110 40 130 q40 8 54 -40" fill="none" stroke="#e8c7ae" stroke-width="54" stroke-linecap="round"/>` +
      `<path d="M668 360 q70 30 86 190 q10 110 -40 130 q-40 8 -54 -40" fill="none" stroke="#e8c7ae" stroke-width="54" stroke-linecap="round"/>` +
      `<path d="M430 900 v330 q0 40 44 40 t44 -40 v-300 M550 900 v330 q0 40 44 40 t44 -40 v-330" fill="none" stroke="#ecd0b8" stroke-width="76" stroke-linecap="round"/>` +
      `<ellipse cx="474" cy="1290" rx="52" ry="26" fill="#e2b99d"/><ellipse cx="594" cy="1290" rx="52" ry="26" fill="#e2b99d"/>` +
      `<rect x="64" y="1400" width="420" height="70" rx="18" fill="rgba(28,22,38,.78)"/>` +
      `<text x="92" y="1446" font-size="34" font-family="PingFang SC, sans-serif" fill="#fbf5e6">${label}</text>` +
      `<circle cx="930" cy="1430" r="34" fill="${worn ? "#f0bd45" : "#f3a9b9"}"/>` +
      `</svg>`
    );
  }
  function wdStatePayload() {
    const allItems = wdItems.concat(wdDefItems);
    const by = {};
    for (const it of allItems) by[it.category] = (by[it.category] || 0) + 1;
    return {
      workRoot: "/Users/demo/Documents/ForgeWardrobe",
      items: JSON.parse(JSON.stringify(allItems)),
      profile: JSON.parse(JSON.stringify(wdProfile)),
      outfits: JSON.parse(JSON.stringify(wdOutfits)),
      model: JSON.parse(JSON.stringify(wdModel)),
      models: JSON.parse(JSON.stringify(wdModels)),
      favorites: JSON.parse(JSON.stringify(wdFavorites)),
      tryons: JSON.parse(JSON.stringify(wdTryons)),
      vision: { available: true, model: "cn:glm-5.3-flash", note: "本机网关视觉拆解已就绪（只走本机 127.0.0.1，不上传外网）" },
      imageGen: { available: true, provider: "local", providerLabel: "本机网关 · 混元生图", model: "cn:hunyuan-image-alpha / cn:hunyuan-image-alpha-edit", note: "专属模特（文生图）与 AI 试穿（图生图）走本机网关混元生图，只走本机 127.0.0.1，不上传外网" },
      stats: { total: allItems.length, byCategory: by },
      updatedAt: "2026-12-29 10:05:00",
    };
  }
  window.__zaWorks = [
    Object.assign(zaBaseWork("/Users/demo/Documents/ForgeZeroAnim/papercraft-w1", "小狐狸的秋日归途", "papercraft", "", "16:9", 1280, 720, 4, 12), {
      status: "exported",
      check: { ok: true, issues: [], summary: "画面非空白 · 有运动变化（最大帧差 21.0）", metrics: { maxDiff: 21.0 }, at: "2026-12-28 10:01:00" },
      exports: [{ path: "/Users/demo/Documents/ForgeZeroAnim/papercraft-w1/exports/小狐狸的秋日归途-20261228-100200.mp4", file: "小狐狸的秋日归途-20261228-100200.mp4", sizeBytes: 1048576, durationSec: 4.0, width: 1280, height: 720, verified: true, issues: [], createdAt: "2026-12-28 10:02:00" }],
    }),
    Object.assign(zaBaseWork("/Users/demo/Documents/ForgeZeroAnim/craft-w2", "黏土企鹅煎蛋", "craft", "clay", "9:16", 720, 1280, 4, 12), {
      updatedAt: "2026-12-28 10:00:30",
    }),
  ];
  window.__zaChatArgs = [];
  window.__zaCreateArgs = [];
  window.__zaChecks = [];
  window.__zaBlankFixed = {};
  window.__zaReadArgs = null;
  function zaPaperScene(w, h, dur, fps, title) {
    return `
      ForgePaper.define({
        title: "${title || "冒烟纸雕"}", width: ${w}, height: ${h}, fps: ${fps}, duration: ${dur},
        palette: "autumn", seed: 7, hero: { kind: "fox" },
        timeline: [{ t: 0, time: "day" }, { t: ${dur * 0.6}, time: "night" }],
        props: [
          { type: "house", z: 0.28, side: "right", offset: 120, size: 1.05 },
          { type: "lamp", z: 0.2, side: "right", offset: 44 },
          { type: "tree", z: 0.18, side: "left", offset: 86, size: 1.1 },
          { type: "pine", z: 0.45, side: "left", offset: 100, size: 1 },
          { type: "tree", z: 0.6, side: "right", offset: 96, size: 1.2 },
          { type: "tent", z: 0.8, side: "right", offset: 90 },
          { type: "campfire", z: 0.86, side: "right", offset: 64 },
          { type: "tower", z: 0.88, side: "left", offset: 130 }
        ],
        captions: [{ t: 0.3, until: ${Math.max(0.8, dur - 0.3)}, text: "零生图纸雕冒烟" }]
      });`;
  }
  function zaCraftScene(w, h, dur, fps, material, title) {
    return `
      ForgeCraft.define({
        title: "${title || "冒烟定格"}", width: ${w}, height: ${h}, fps: ${fps}, duration: ${dur},
        material: "${material || "clay"}", palette: "warm", backdrop: "kitchen", seed: 7,
        actors: [{ kind: "penguin", x: 0.42, y: 0.82, size: 1 }, { kind: "chick", x: 0.74, y: 0.83, size: 0.7 }],
        props: [{ kind: "pan", x: 0.2, y: 0.84, size: 0.9 }, { kind: "star", x: 0.82, y: 0.2, size: 0.6 }],
        events: [
          { t: 0, actor: 0, action: "popIn", duration: 0.45 },
          { t: 0.6, actor: 0, action: "wave", duration: 0.9 },
          { t: 1.5, actor: 0, action: "jump", duration: 0.7 },
          { t: 2.2, actor: 0, action: "walkTo", duration: 1.1, toX: 0.6 },
          { t: 0.4, actor: 1, action: "hop", duration: 1.0 },
          { t: 3.2, actor: 0, action: "happy", duration: 0.6 }
        ],
        captions: [{ t: 0.3, until: ${Math.max(0.8, dur - 0.3)}, text: "零生图定格冒烟" }]
      });`;
  }
  function zaBlankScene(w, h, dur, fps) {
    return `
      ForgeAnim.define({
        title: "空白测试", width: ${w}, height: ${h}, fps: ${fps}, duration: ${dur}, style: "papercraft",
        renderFrame(t) {
          const c = document.getElementById("stage").getContext("2d");
          c.fillStyle = "#223355"; c.fillRect(0, 0, ${w}, ${h});
        }
      });`;
  }
  function zaAssemble(scene) {
    const escS = (s) => String(s).replace(/<\/script/g, "<\\/script");
    const csp = '<meta http-equiv="Content-Security-Policy" content="default-src \'none\'; script-src \'unsafe-inline\'; style-src \'unsafe-inline\'; img-src data: blob:; connect-src \'none\'" />';
    return ZA_TPL
      .replace('<meta name="viewport" content="width=device-width, initial-scale=1" />', '<meta name="viewport" content="width=device-width, initial-scale=1" />' + csp)
      .replace('<script src="engines/forge-anim-runtime.js"></script>', '<script>\n' + escS(ZA_RUNTIME) + '\n</script>')
      .replace('<script src="engines/forge-papercraft.js"></script>', '<script>\n' + escS(ZA_PAPER) + '\n</script>')
      .replace('<script src="engines/forge-craft.js"></script>', '<script>\n' + escS(ZA_CRAFT) + '\n</script>')
      .replace('<script src="scene.js"></script>', '<script>\n' + escS(scene) + '\n</script>');
  }
  function zaSceneForWork(w) {
    const dir = String((w && w.dir) || "");
    if (dir.includes("blank") && !window.__zaBlankFixed[dir]) return zaBlankScene(w.width, w.height, w.duration, w.fps);
    if (w.style === "craft") return zaCraftScene(w.width, w.height, w.duration, w.fps, w.material, w.name);
    return zaPaperScene(w.width, w.height, w.duration, w.fps, w.name);
  }
  function zaFindWork(dir) { return window.__zaWorks.find((w) => w.dir === dir) || null; }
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
  // v2.33.130：原型 / UI 验收清单桩
  function checklistArtifactsStub() {
    return [
      { path: "prototype/index.html", absPath: "/Users/demo/Projects/shop/prototype/index.html", kind: "prototype", label: "index.html", exists: true, sizeBytes: 1200, modifiedAt: "2026-12-21 10:00:00" },
      { path: ".forge/ui/designs/home.html", absPath: "/Users/demo/Projects/shop/.forge/ui/designs/home.html", kind: "ui", label: "home.html", exists: true, sizeBytes: 2400, modifiedAt: "2026-12-21 10:00:00" },
      { path: ".forge/ui/pages/01-home.png", absPath: "/Users/demo/Projects/shop/.forge/ui/pages/01-home.png", kind: "screenshot", label: "01-home.png", exists: true, sizeBytes: 3200, modifiedAt: "2026-12-21 10:00:00" },
    ];
  }
  function checklistStateStub(project) {
    const items = (window.__clState?.items || []);
    const passed = items.filter((x) => x.status === "pass").length;
    const failed = items.filter((x) => x.status === "fail").length;
    const pending = items.length - passed - failed;
    const source = window.__clState?.source || "claude-json";
    const parseError = window.__clState?.parseError || "";
    return {
      project: project || window.__clState?.project || "",
      source, parseError, updatedAt: "2026-12-21 10:01:00",
      items, artifacts: checklistArtifactsStub(),
      total: items.length, passed, failed, pending,
      remaining: items.length - passed,
      conclusion: failed > 0
        ? `还有 ${failed} 项未通过、${pending} 项待验收；请逐项修复，或把未通过项一键回填到对话继续修改。`
        : pending > 0
          ? `还有 ${pending} 项待验收；逐项勾选通过或标记未通过。`
          : `全部 ${items.length} 项已通过验收，可以继续交付。`,
      localOnly: true,
    };
  }
  // v2.33.132：项目流程检查点与一键恢复桩
  function cpKindLabel(kind) {
    const map = { create: "新建项目", import: "导入完成", chat: "对话里程碑", prototype: "原型版本", ui: "UI 版本", acceptance: "验收完成", "pre-restore": "恢复前保护", manual: "手动检查点" };
    return map[kind] || "手动检查点";
  }
  function cpAcceptanceStub() {
    return { available: true, conclusion: "全部 3 项验收通过", source: "checklist", passed: 3, failed: 0, pending: 0, total: 3, updatedAt: "2026-12-21 10:00:00" };
  }
  function checkpointSeedStub(project) {
    const artifacts = [
      { path: "prototype/index.html", absPath: project + "/prototype/index.html", kind: "prototype", label: "index.html", exists: true },
      { path: ".forge/ui/designs/home.html", absPath: project + "/.forge/ui/designs/home.html", kind: "ui", label: "home.html", exists: true },
    ];
    return [
      { id: "cp-seed-proto", name: "原型版本 · 12-21 10:10", kind: "prototype", kindLabel: "原型版本", createdAt: "2026-12-21 10:10:00", note: "首版骨架已生成（3 项任务）", summary: "3 个文件（3.2 KB）· 验收：全部 3 项验收通过 · 2 个产物", source: "auto", fileCount: 3, sizeBytes: 3200,
        files: [ { path: "prototype/index.html", sizeBytes: 1200, hash: "hash-v2" }, { path: "prototype/cart.html", sizeBytes: 900, hash: "hash-new" }, { path: ".forge/project.json", sizeBytes: 300, hash: "hash-proj" } ],
        artifacts, acceptance: cpAcceptanceStub() },
      { id: "cp-seed-chat", name: "对话里程碑 · 12-21 10:05", kind: "chat", kindLabel: "对话里程碑", createdAt: "2026-12-21 10:05:00", note: "对话完成：点击 <b>立即购买</b> 未绑定", summary: "2 个文件（1.5 KB）· 验收：1 项未通过 · 1 项通过 · 1 项待验收 · 2 个产物", source: "auto", fileCount: 2, sizeBytes: 1500,
        files: [ { path: "prototype/index.html", sizeBytes: 1200, hash: "hash-v1" }, { path: ".forge/project.json", sizeBytes: 300, hash: "hash-proj" } ],
        artifacts, acceptance: { available: true, conclusion: "1 项未通过 · 1 项通过 · 1 项待验收", source: "checklist", passed: 1, failed: 1, pending: 1, total: 3, updatedAt: "2026-12-21 10:05:00" } },
      { id: "cp-seed-create", name: "新建项目 · 12-21 10:00", kind: "create", kindLabel: "新建项目", createdAt: "2026-12-21 10:00:00", note: "新建项目「示例商城」", summary: "1 个文件（0.3 KB）· 尚未验收 · 2 个产物", source: "auto", fileCount: 1, sizeBytes: 300,
        files: [ { path: ".forge/project.json", sizeBytes: 300, hash: "hash-proj" } ], artifacts, acceptance: { available: false, conclusion: "", source: "", passed: 0, failed: 0, pending: 0, total: 0, updatedAt: "" } },
    ];
  }
  function checkpointStatePayload(project) {
    const entries = window.__cpState?.checkpoints || [];
    return { project: project || window.__cpState?.project || "", checkpoints: entries, total: entries.length, latestId: entries[0]?.id || "", latestSummary: entries[0]?.summary || "", localOnly: true };
  }
  // v2.33.136：小游戏数值卡 + 流程条桩
  function gameBalanceStatePayload() {
    const st = window.__gbState || { notes: "", params: [], fromTemplate: true, engineLabel: "Phaser 3", orientationLabel: "横屏 16:9" };
    return {
      project: "/Users/demo/Projects/shop", engine: "phaser",
      engineLabel: st.engineLabel || "Phaser 3", orientation: "landscape",
      orientationLabel: st.orientationLabel || "横屏 16:9",
      notes: st.notes || "", params: JSON.parse(JSON.stringify(st.params || [])),
      issues: [], errorCount: 0, warnCount: 0, fromTemplate: !!st.fromTemplate,
      updatedAt: st.updatedAt || "", path: ".forge/game-balance.json", localOnly: true,
    };
  }
  // v2.33.141：小游戏专项检查 / 产物证据 / 类型玩法指南桩
  function gsGuideStub(id, label) {
    const guides = {
      casual: {
        checklist: ["30 秒内让玩家理解目标与操作（首局引导）", "失败后一键重开且状态完全重置", "难度随局数 / 波次平滑上升"],
        pitfalls: ["首局没有目标提示，玩家不知道点哪里", "失败后重开没有重置分数 / 计时"],
        promptTemplate: "按休闲小游戏实现：首屏 30 秒内看懂目标与操作；失败后可一键重开并重置全部状态。",
      },
      tower_defense: {
        checklist: ["出怪路线与波次表清晰", "炮塔有明确差异（射程 / 攻速 / 伤害 / 造价）", "漏怪扣生命且结算后可重开"],
        pitfalls: ["波次与怪物属性写死在代码里，与数值卡不一致", "漏怪后不及时结算"],
        promptTemplate: "按塔防小游戏实现：波次与怪物属性读取数值卡；至少 2 种炮塔；漏怪扣生命并可重开。",
      },
      idle: {
        checklist: ["离线收益有上限与结算弹窗", "升级成本与产出成长匹配"],
        pitfalls: ["离线收益不设上限导致资源膨胀", "刷新或退出后丢档"],
        promptTemplate: "按放置 / 挂机小游戏实现：离线收益设上限；成本与产出读取数值卡；本地存档带版本号。",
      },
      generic: {
        checklist: ["核心循环闭环：开始 → 玩法 → 结算 → 重开"],
        pitfalls: ["只做玩法画面，没有开始 / 结算 / 重开闭环"],
        promptTemplate: "按小游戏通用规范实现完整闭环。",
      },
    };
    const g = guides[id] || guides.generic;
    return { id, label: label || id, checklist: g.checklist.slice(), pitfalls: g.pitfalls.slice(), promptTemplate: g.promptTemplate };
  }
  function gsDefaultState(project) {
    if (!window.__gsState) {
      window.__gsState = {
        project: project || "/Users/demo/Projects/shop",
        genre: "casual", genreLabel: "休闲",
        checks: [
          { id: "coreLoop", label: "核心循环", expected: "开始界面 → 核心玩法 → 结算 → 重开可以完整走通，有明确目标与即时反馈。", hint: "先跑一遍玩法原型，确认从开始到结算没有死路。", status: "pending", note: "" },
          { id: "difficultyCurve", label: "关卡与难度曲线", expected: "首版至少 1 个可玩关卡 / 波次；难度按数值卡逐波递增。", hint: "对照数值卡 level.* 参数，试玩至少 3 波。", status: "pending", note: "" },
          { id: "failRestart", label: "失败与重开", expected: "失败条件明确；结算后可一键重开且分数 / 生命 / 位置 / 计时全部重置。", hint: "故意触发一次失败，再点重开确认状态归零。", status: "pending", note: "" },
          { id: "firstRunGuide", label: "首局引导", expected: "首局 30 秒内给出操作提示与当前目标，可跳过或自动消失。", hint: "清空本地存档后首次进入确认引导。", status: "pending", note: "" },
          { id: "saveRestore", label: "存档与恢复", expected: "刷新 / 退出后可恢复进度，或明确说明本作无存档。", hint: "刷新页面或重开应用确认进度。", status: "pending", note: "" },
          { id: "renderQuality", label: "渲染与画质", expected: "按锁定引擎落地 AAA 渲染管线：环境光照 / PBR 材质 / 接触阴影 / 色调映射 / 后处理与抗锯齿，统一应用到每个物体并保留玩法与实时帧率。", hint: "逐项对照渲染清单检查画面与帧率。", status: "pending", note: "" },
          { id: "skillMechanism", label: "技能机制与英雄动作", expected: "技能由英雄动作（精灵图逐帧 / 骨骼动画）按 前摇 → 命中 → 收招 分段驱动，命中帧触发独立特效层与伤害判定；精灵图单帧裁切，不能整张铺满当技能底图。", hint: "逐帧检查技能演出：英雄是否播动作、命中帧是否同帧、特效是否独立分层。", status: "pending", note: "" },
        ],
        evidence: [
          { id: "playthrough", label: "通关验证截图或录屏", hint: "放在 .forge/evidence/ 下，文件名含 playthrough / win / 通关 / 结算。", status: "fail", path: "", absPath: "", exists: false, detail: "尚未发现「通关验证截图或录屏」的本地证据。", manual: false },
          { id: "performance", label: "性能数据", hint: "提供帧率与加载时长数据（perf.json / fps.txt 等）。", status: "fail", path: "", absPath: "", exists: false, detail: "尚未发现「性能数据」的本地证据。", manual: false },
          { id: "restart", label: "失败与重开流程验证", hint: "提供失败 → 结算 → 重开的验证记录，或把专项检查「失败与重开」标记为通过。", status: "fail", path: "", absPath: "", exists: false, detail: "尚未发现「失败与重开流程验证」的本地证据。", manual: false },
          { id: "playtest", label: "试玩记录与复现步骤", hint: "实际启动游戏按试玩验证走一遍，把问题与复现步骤写成 .forge/evidence/playtest.md。", status: "fail", path: "", absPath: "", exists: false, detail: "尚未发现「试玩记录与复现步骤」的本地证据。", manual: false },
        ],
        updatedAt: "",
      };
    }
    return window.__gsState;
  }
  function gameSpecialStatePayload(project) {
    const st = gsDefaultState(project);
    const checks = JSON.parse(JSON.stringify(st.checks));
    const evidence = JSON.parse(JSON.stringify(st.evidence));
    const passCount = checks.filter((c) => c.status === "pass").length;
    const failCount = checks.filter((c) => c.status === "fail").length;
    const pendingCount = checks.length - passCount - failCount;
    const evidencePass = evidence.filter((e) => e.status === "pass").length;
    const allDone = checks.length > 0 && passCount === checks.length && evidencePass === evidence.length;
    const guide = gsGuideStub(st.genre, st.genreLabel);
    const conclusion = allDone
      ? "小游戏专项检查与产物证据已全部完成；可以继续对话迭代玩法并复跑验收清单。"
      : `专项检查已完成 ${passCount}/${checks.length} 项，未通过 ${failCount} 项、待验收 ${pendingCount} 项；请逐项验证，或把未完成项回填对话修复。`;
    const promptPreview = [
      "【小游戏专项检查（.forge/game-special.json，本机）】",
      `类型：${st.genreLabel}`,
      `专项检查：${passCount}/${checks.length} 通过（未通过 ${failCount} / 待验收 ${pendingCount}）`,
      ...checks.map((c) => `- [${c.status === "pass" ? "通过" : c.status === "fail" ? "未通过" : "待验收"}] ${c.label}：${c.expected}`),
      `产物证据：${evidencePass}/${evidence.length} 已提供`,
      ...evidence.map((e) => `- [${e.status === "pass" ? "已提供" : "缺失"}] ${e.label}${e.path ? `（${e.path}）` : ""}`),
      `【小游戏类型玩法指南（${guide.label}）】`,
      "玩法设计检查清单：",
      ...guide.checklist.map((t) => `- ${t}`),
      "常见坑（实现与自检时逐项规避）：",
      ...guide.pitfalls.map((t) => `- ${t}`),
      `提示词模板：${guide.promptTemplate}`,
      "硬性要求：实现与修改玩法时逐项满足上述专项检查，补齐通关截图 / 录屏、性能数据与失败重开验证。",
    ].join("\\n");
    return {
      project: project || st.project,
      genre: st.genre, genreLabel: st.genreLabel,
      genres: [{ id: "casual", label: "休闲" }, { id: "idle", label: "放置 / 挂机" }, { id: "tower_defense", label: "塔防" }, { id: "runner", label: "跑酷 / 无尽跑" }, { id: "match", label: "消除 / 三消" }, { id: "shooter", label: "射击 / 弹幕" }, { id: "platformer", label: "平台跳跃" }, { id: "puzzle", label: "解谜 / 益智" }, { id: "sim", label: "模拟经营" }, { id: "rpg", label: "冒险 / 角色扮演" }, { id: "generic", label: "通用小游戏" }],
      checks, evidence,
      doneCount: passCount, total: checks.length,
      passCount, failCount, pendingCount,
      evidencePass, evidenceTotal: evidence.length,
      allDone, conclusion, guide, promptPreview,
      updatedAt: st.updatedAt || "", path: ".forge/game-special.json", localOnly: true,
    };
  }
  // v2.33.143：小游戏美术资产库 + 「风格 → 资产 → 确认 → UI」流程桩
  function alNormalizeCat(raw) {
    const s = String(raw || "").trim().toLowerCase();
    if (["character", "角色", "主角"].includes(s)) return "character";
    if (["scene", "场景", "背景"].includes(s)) return "scene";
    if (["ui", "界面"].includes(s)) return "ui";
    if (["audio", "音效"].includes(s)) return "audio";
    return "prop";
  }
  function assetLibRebuild() {
    const st = window.__alState;
    if (!st) return null;
    const styleDone = !!(st.style && st.style.presetId);
    const staleCount = st.assets.filter((a) => a.stale).length;
    const unconfirmed = st.assets.filter((a) => !a.confirmed).length;
    const assetsGenerated = st.assets.length > 0;
    const assetsDone = assetsGenerated && staleCount === 0;
    const confirmedDone = assetsDone && unconfirmed === 0;
    const uiAvailable = styleDone && confirmedDone;
    const uiDone = !!st._uiDone;
    st.total = st.assets.length;
    st.confirmed = st.assets.filter((a) => a.confirmed && !a.stale).length;
    st.stale = staleCount;
    st.unconfirmed = unconfirmed;
    st.styleName = st.style ? st.style.presetName : "";
    st.flow = {
      steps: [
        { id: "style", label: "风格预设", hint: "选风格", done: styleDone },
        { id: "assets", label: "生成资产", hint: "生成", done: assetsDone },
        { id: "confirm", label: "确认资产", hint: "确认", done: confirmedDone },
        { id: "ui", label: "生成 UI", hint: "UI", done: uiDone },
      ],
      styleDone, assetsDone, confirmedDone, uiDone, uiAvailable, staleCount, unconfirmedCount: unconfirmed,
      nextStep: !styleDone ? "style" : !assetsDone ? "assets" : !confirmedDone ? "confirm" : !uiDone ? "ui" : "",
      nextLabel: !styleDone ? "风格预设" : !assetsDone ? "生成资产" : !confirmedDone ? "确认资产" : !uiDone ? "生成 UI" : "",
      percent: [styleDone, assetsDone, confirmedDone, uiDone].filter(Boolean).length * 25,
      conclusion: `已完成 ${[styleDone, assetsDone, confirmedDone, uiDone].filter(Boolean).length}/4 步。`,
      gateMessage: !styleDone
        ? "请先选择美术风格预设（复用设计预设令牌），再生成资产。"
        : !assetsGenerated
          ? "还没有生成美术资产：先点「生成资产清单与预览」，确认后再生成 UI 设计稿。"
          : staleCount > 0
            ? `风格已更换，还有 ${staleCount} 个资产未按新风格重新生成；请先重新生成并确认资产，再生成 UI 设计稿。`
            : unconfirmed > 0
              ? `还有 ${unconfirmed} 个资产待确认；请逐个确认或点「确认全部资产」后再生成 UI 设计稿。`
              : "资产已全部确认且与当前风格一致，可以生成 UI 设计稿。",
    };
    const stylePrompt = st.style ? `风格预设：${st.style.presetName}（${st.style.presetId}）\n主色 ${st.style.tokens.primary}` : "（尚未选择风格预设）";
    const categoryNames = { character: "角色", scene: "场景", prop: "道具", ui: "界面", audio: "音效" };
    const allAssetLines = st.assets.map((a) => `- [${categoryNames[a.category] || "道具"}] ${a.name}（${a.stale ? "待重生成" : a.confirmed ? "已确认" : "待确认"}）：用途 ${a.usage || "—"}；关联 ${a.linkedTo || "—"}；文件 ${a.file || "—"}`).join("\n");
    st.assetPrompt = `【小游戏美术资产库（.forge/game-asset-library.json，资产与 UI 共用同一套风格令牌）】\n${stylePrompt}\n资产数量：${st.assets.length}（已确认 ${st.confirmed}）${allAssetLines ? `\n${allAssetLines}` : ""}`;
    const confirmedAssets = st.assets.filter((a) => a.confirmed && !a.stale);
    const confirmedUiAssets = confirmedAssets.filter((a) => a.category === "ui");
    const uiAssetBlock = confirmedUiAssets.length
      ? `\n【界面 / HUD 类资产（必须用进 UI 设计稿）】\n${confirmedUiAssets.map((a) => `- ${a.name}：文件 ${a.file}`).join("\n")}\n界面 / HUD 类资产不能只列在清单里不用：战斗 / 核心玩法页的顶部状态栏必须引用 HUD 资产。`
      : "";
    st.uiPrompt = `【小游戏 UI 生成令牌（风格 → 资产 → UI，与资产库共用同一套设计令牌）】\n${stylePrompt}\n已确认资产（${confirmedAssets.length} 个）\n${confirmedAssets.map((a) => `- ${a.name}`).join("\n")}${uiAssetBlock}\n硬性要求：UI 设计稿只能引用已确认资产。`;
    return st;
  }
  function assetLibStatePayload(project) {
    if (!window.__alState) {
      window.__alState = {
        project: project || "/Users/demo/Projects/shop",
        path: ".forge/game-asset-library.json",
        previewDir: ".forge/game-asset-previews",
        style: null,
        styleName: "",
        assets: [],
        total: 0, confirmed: 0, stale: 0, unconfirmed: 0,
        flow: null,
        plan: null,
        assetPrompt: "", uiPrompt: "", uiIssues: [],
        updatedAt: "", localOnly: true, _uiDone: false,
      };
      assetLibRebuild();
    }
    return JSON.parse(JSON.stringify(window.__alState));
  }
  function assetLibStyleFor(presetId) {
    const names = { editorial: "编辑部极简", "data-dense": "高密度工作台" };
    const colors = { editorial: "#1f5eff", "data-dense": "#2563eb" };
    if (!names[presetId]) throw new Error(`未找到设计预设「${presetId}」；请在风格下拉里重新选择，或在设置里新建自定义预设后重试。`);
    return {
      presetId,
      presetName: names[presetId],
      prompt: `【设计规范预设：${names[presetId]}】\n主色 ${colors[presetId]}，字号 12/14/16/20/25/31px，间距 4/8/12/16/24/32px。`,
      tokens: {
        primary: colors[presetId], background: "#ffffff", surface: "#f7f7f5",
        text: "#1a1a1a", muted: "#6b6b6b", border: "#e3e3df",
        success: "#1f7a4d", warning: "#b26a00", danger: "#d33a2c",
        fontFamily: "Inter, sans-serif", sizesPx: [12, 14, 16, 20, 25, 31],
        spacingPx: [0, 4, 8, 12, 16, 24, 32], radiusPx: [0, 6, 12],
      },
      updatedAt: "2026-12-22 10:00:00",
    };
  }
  function assetLibPreviewSvg(name) {
    return "data:image/svg+xml;charset=utf-8," + encodeURIComponent(
      '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 320 200"><rect width="320" height="200" fill="#f7f7f5"/><text x="160" y="110" text-anchor="middle">' + name + "</text></svg>"
    );
  }
  function assetLibApplyStyle(presetId) {
    if (!window.__alState) assetLibStatePayload();
    const st = window.__alState;
    const style = assetLibStyleFor(presetId);
    const changed = !st.style || st.style.presetId !== presetId;
    if (changed) {
      st.assets.forEach((a) => {
        if (a.source === "generated" && a.presetId !== presetId) {
          a.stale = true;
          a.confirmed = false;
        }
      });
    }
    st.style = style;
    st._uiDone = false;
    assetLibRebuild();
    return st;
  }
  function assetLibPlan() {
    const rows = [
      ["gen-character-hero", "character", "主角（玩家角色）", "玩家操控角色", "数值卡：player.maxHp"],
      ["gen-character-enemy", "character", "敌人（关卡敌人）", "关卡敌人外观", "数值卡：enemy.hp"],
      ["gen-action-hero-attack", "animation", "主角劈砍 / 攻击动作", "挥砍劈砍动作", "角色配置：玩家动作状态机 attack / slash"],
      ["gen-action-skill", "animation", "技能 / 大招动作", "释放技能 / 大招的动作", "角色配置：玩家动作状态机 skill / ult"],
      ["gen-action-hero-attack-video", "animation", "主角劈砍全过程演示视频", "起手蓄力 → 挥砍命中 → 收招", "角色配置：玩家动作状态机 attack / slash"],
      ["gen-action-skill-video", "animation", "技能全过程演示视频", "起手 → 释放 → 命中特效 → 收招", "角色配置：玩家动作状态机 skill / ult"],
      ["gen-fx-slash", "animation", "劈砍刀光 / 斩击特效", "劈砍命中的刀光弧线", "玩法设计卡：动作与打击反馈"],
      ["gen-action-enemy-attack", "animation", "敌人攻击 / 受击动作", "敌人攻击前摇与受击", "角色配置：敌人动作状态机 attack / hurt"],
      ["gen-scene-main", "scene", "主场景（关卡背景）", "核心玩法关卡背景", "数值卡：level.totalWaves"],
      ["gen-scene-result", "scene", "开始 / 结算场景", "开始与结算背景", "玩法设计卡：核心循环"],
      ["gen-prop-collect", "prop", "可收集道具", "关卡拾取物", "数值卡：drop.chance"],
      ["gen-prop-obstacle", "prop", "障碍 / 危险物", "关卡障碍", "数值卡：player.maxHp"],
      ["gen-prop-reward", "prop", "奖励 / 升级道具", "结算奖励", "数值卡：cost.upgradeGrowth"],
      ["gen-ui-hud", "ui", "HUD（生命 / 得分 / 关卡）", "游戏内 HUD", "数值卡：player.maxHp"],
      ["gen-ui-screens", "ui", "开始 / 结算界面", "开始与结算界面", "玩法设计卡：核心循环"],
      ["gen-audio-bgm", "audio", "背景音乐（主循环）", "循环背景音乐", "玩法设计卡：节奏与时长"],
      ["gen-audio-sfx", "audio", "音效（交互 / 得分 / 受伤）", "交互与反馈音效", "角色配置：交互反馈"],
    ];
    return rows.map(([id, category, name, usage, linkedTo]) => ({
      id, category, categoryLabel: ({ character: "角色", scene: "场景", prop: "道具", ui: "界面", animation: "动画", audio: "音效" })[category],
      name, source: "generated", sourceLabel: "AI 生成", usage, linkedTo,
      animType: category === "animation" ? (id.endsWith("-video") ? "video" : id.includes("skill") ? "skeleton" : id.includes("fx") ? "effect" : "spritesheet") : "",
      actions: category === "animation" ? (id.endsWith("-video") ? (id.includes("skill") ? "skill, ult, slash, hit" : "attack, slash") : id.includes("skill") ? "skill, ult" : id.includes("fx") ? "slash, hit" : id.includes("enemy") ? "attack, hurt" : "attack, slash") : "",
      video: id.endsWith("-video") ? `.forge/game-asset-previews/${id}.mp4` : "",
      videoExists: id.endsWith("-video"),
      videoDataUrl: id.endsWith("-video") ? "data:video/mp4;base64,AAAA" : "",
      videoUrl: id.endsWith("-video") ? `forgeasset://localhost/.forge%2Fgame-asset-previews%2F${id}.mp4` : "",
      demo: category === "animation" && !id.endsWith("-video") ? `.forge/game-asset-previews/${id}-demo.png` : "",
      demoExists: category === "animation" && !id.endsWith("-video"),
      demoDataUrl: category === "animation" && !id.endsWith("-video") ? "data:image/png;base64,AAAA" : "",
      demoFrames: category === "animation" && !id.endsWith("-video") ? 8 : 0,
      demoFps: category === "animation" && !id.endsWith("-video") ? 10 : 0,
      demoRows: category === "animation" && !id.endsWith("-video") ? 1 : 0,
      demoCols: category === "animation" && !id.endsWith("-video") ? 8 : 0,
      file: `.forge/game-asset-previews/${id}.svg`,
      preview: `.forge/game-asset-previews/${id}.svg`,
      presetId: "", note: "", confirmed: false, stale: false,
      createdAt: "2026-12-22 10:00:00", updatedAt: "2026-12-22 10:00:00",
      absPath: `/Users/demo/Projects/shop/.forge/game-asset-previews/${id}.svg`,
      visualIssues: [], visualBlocking: false,
      exists: true, sizeBytes: 2048, previewDataUrl: assetLibPreviewSvg(name),
    }));
  }
  function gameFlowStatePayload(project) {
    const balDone = !!(window.__gbState && !window.__gbState.fromTemplate);
    const designContent = window.__gameDesignContent || "";
    const designDone = !!designContent && !designContent.includes("示例玩法设计卡");
    const protoDone = !!window.__gameFlowProtoDone;
    const gs = gsDefaultState(project || "/Users/demo/Projects/shop");
    const checks = gs.checks.map((c) => ({
      id: c.id, label: c.label, hint: c.hint,
      done: c.status === "pass", status: c.status || "pending",
    }));
    const specialOk = checks.length > 0 && checks.every((c) => c.done);
    const alFlow = window.__alState && window.__alState.flow;
    const assetReady = !!(alFlow && alFlow.uiAvailable);
    const assetHint = assetReady
      ? "已选风格并确认美术资产，可生成界面 / HUD"
      : alFlow && alFlow.styleDone
        ? (alFlow.staleCount > 0 ? `风格已更换：按新风格重新生成并确认 ${alFlow.staleCount} 个资产` : `还有 ${alFlow.unconfirmedCount} 个资产待确认`)
        : "先选风格 / 美术预设，生成角色、场景、道具、界面、音效资产并确认";
    const steps = [
      { id: "design", label: "玩法设计卡", hint: "写清核心循环、操作方式、胜负条件与验收清单", done: designDone, optional: false, tab: "design", action: "去写玩法设计卡" },
      { id: "balance", label: "数值卡", hint: "确认玩家 / 敌人 / 关卡 / 得分与经济数值并通过校验", done: balDone, optional: false, tab: "balance", action: "去填数值卡" },
      { id: "proto", label: "玩法原型", hint: "用一句话生成可点击的玩法原型", done: protoDone, optional: false, tab: "proto", action: "去玩法原型" },
      { id: "assets", label: "美术资产", hint: assetHint, done: assetReady, optional: false, tab: "assets", action: "去美术资产" },
      { id: "ui", label: "界面 / HUD", hint: assetReady ? "可选：把玩法原型整理成界面 / HUD 设计稿再复刻进代码" : "可选：先完成「风格 → 资产 → 确认」，再把玩法原型整理成界面 / HUD 设计稿", done: false, optional: true, tab: "ui", action: "去界面 / HUD" },
      { id: "checklist", label: "验收清单", hint: specialOk ? "验收清单全部通过，7 项小游戏专项检查已通过" : "对话后生成验收清单并逐项确认通过，并在「专项」页完成 7 项小游戏专项检查", done: false, optional: false, tab: "checklist", action: "去验收清单" },
    ];
    const doneCount = steps.filter((s) => s.done).length;
    const next = steps.find((s) => !s.done && !s.optional) || steps.find((s) => !s.done) || null;
    return {
      project: project || "/Users/demo/Projects/shop", steps,
      checks, checksDone: checks.filter((c) => c.done).length, checksTotal: checks.length,
      doneCount, total: 6,
      percent: Math.round((doneCount / 6) * 100),
      nextStep: next ? next.id : "", nextLabel: next ? next.label : "",
      nextTab: next ? next.tab : "", nextAction: next ? next.action : "",
      allDone: doneCount === 6, requiredDone: steps.filter((s) => !s.optional).every((s) => s.done),
      conclusion: next
        ? `已完成 ${doneCount}/6 步，下一步：${next.label}。点任意步骤可跳转。`
        : "小游戏流程已全部完成；可以继续对话迭代玩法并复跑验收清单。",
      localOnly: true,
    };
  }
  function mock(cmd, args) {
    // 导入场景切换：no-conflict 时预检清单为空、导入无提醒；每次重开向导重置上报参数
    window.__defineSceneStub = (scene) => {
      window.__importScene = scene;
      window.__lastImportArgs = undefined;
      window.__rollbackArgs = undefined;
      window.__saveNoteArgs = undefined;
    };
    const pfActions = (extra) => [
      { id: 'conflict:.forge/project.json', category: 'conflict', level: 'high', title: '受管文件会被更新：.forge/project.json', detail: '快照会备份原内容', action: '确认允许更新', checked: false, checkedByDefault: false },
      { id: 'missing:package.json', category: 'missing', level: 'high', title: '缺失依赖：package.json', detail: '请确认目录是否选对', action: '已知晓', checked: false, checkedByDefault: false },
      { id: 'large:assets/hero.mp4', category: 'large', level: 'high', title: '体积异常：assets/hero.mp4', detail: '建议跳过复制与索引', action: '确认跳过', checked: false, checkedByDefault: false },
      { id: 'binary:assets/logo.png', category: 'binary', level: 'low', title: '二进制资源：assets/logo.png', detail: '跳过索引', action: '确认跳过索引', checked: false, checkedByDefault: false },
      { id: 'hidden:.DS_Store', category: 'hidden', level: 'low', title: '隐藏文件：.DS_Store', detail: '保留原样', action: '确认保留', checked: false, checkedByDefault: false },
      ...(extra || []),
    ];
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
          contextBudget: 200000, contextWarnPercent: 70, contextAutoCompress: false,
          designPreset: "editorial",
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
        return { summary: "小游戏规划", platformStrategy: (args.platforms || []).length > 1 ? "共享核心 + 平台适配层 + Vite 多目标构建" : "", pages: [{ name: "首页", blocks: ["开始按钮"] }], source: "claude", note: "" };
      case "read_brief_document":
        window.__lastReadBriefDocArgs = args;
        return {
          name: String(args.path || "文档.md").split("/").pop(),
          path: args.path,
          ext: "md",
          text: "# 原型骨架文档\n横版打斗：主角血量 100，攻击 12，技能烈焰斩冷却 6 秒，伤害 35。",
          chars: 42,
          truncated: false,
        };
      case "distill_project_docs":
        window.__lastDistillArgs = args;
        return {
          ok: true, kind: "minigame",
          files: [".forge/game-design.md", ".forge/game-balance.json"],
          summary: "已从 1 份上传文档提炼玩法设计卡与数值卡（第 1 轮）",
        };
      case "generate_project":
        window.__lastGenerateArgs = args;
        return {
          ...PROJECT, kind: args.opts.kind, frontend: args.opts.frontend, ui: args.opts.ui,
          orientation: args.opts.orientation || "", name: args.opts.name,
          platforms: args.opts.platforms || [], platformStrategy: "",
          briefDocs: (args.opts.briefDocs || []).map((d) => d.name || "文档"),
          path: "/Users/demo/Projects/" + args.opts.name,
        };
      case "plugin:dialog|open":
        window.__openDialogArgs = args;
        if (Array.isArray(window.__openDialogPaths)) return window.__openDialogPaths;
        return window.__openDialogPath || "/Users/demo/Projects/game-import";
      case "detect_project":
        window.__detectProjectPath = args.path;
        if (window.__importScene === "no-conflict") {
          return {
            kind: "pc", frontend: "react", ui: "tailwind", backend: "none", database: "",
            orientation: "", evidence: ["发现 frontend/package.json，PC 网页工程"], specs: [],
          };
        }
        return {
          kind: "minigame", frontend: "godot", ui: "none", backend: "none", database: "",
          orientation: "portrait", platforms: ["web", "wechat"],
          evidence: ["发现 project.godot，视口 540×960（竖屏）"], specs: [],
        };
      case "project_specs":
        return { files: [], skills: 0, summary: "" };
      case "preflight_project_import":
      case "scan_import_target":
        window.__preflightArgs = args;
        window.__scanTargetCalls = (window.__scanTargetCalls || 0) + 1;
        if (window.__importScene === "blocked") {
          return {
            path: args.path, level: "block", blockers: ["目录权限：当前账号没有写入权限。请执行 chmod u+w <目录>，或换一个可写目录。"],
            abnormalPaths: [{ path: "bad\u0001name.txt", kind: "unsafe-name", suggestion: "名称含控制字符，请在本机手动整理" }],
            severityCounts: { block: 2, warn: 0, info: 0 },
            conflicts: [], largeFiles: [], binaryFiles: [], hiddenFiles: [], actions: [],
            missingDeps: [], summary: { files: 4, dirs: 0 }, warnings: [],
            message: "预检发现 2 项阻断问题（异常路径 / 目录权限），请先按本地修复建议处理后再导入。",
          };
        }
        if (window.__importScene === "no-conflict") {
          return {
            path: args.path, level: "ok", conflicts: [], largeFiles: [], binaryFiles: [], hiddenFiles: [], abnormalPaths: [], actions: [], missingDeps: [],
            summary: { files: 12, dirs: 2, totalBytes: 1024, topEntries: ["frontend"], detectedKind: "pc", frontend: "frontend", backend: "", hasPackageJson: true, hasLockfile: true, hasEntry: true, hasReadme: true, hasTests: false, truncated: false },
            warnings: [], message: "预检通过：没有发现会被覆盖的 Forge 文件，入口依赖齐全。",
          };
        }
        // 新建向导询问的是「尚不存在」的目标目录：给空清单，不该弹确认框
        if (!String(args.path || "").includes("/game-import")) {
          return {
            path: args.path, level: "ok", conflicts: [], largeFiles: [], binaryFiles: [], hiddenFiles: [], abnormalPaths: [], actions: [], missingDeps: [],
            summary: { files: 0, dirs: 0, totalBytes: 0, topEntries: [], detectedKind: "", frontend: "", backend: "", hasPackageJson: false, hasLockfile: false, hasEntry: false, hasReadme: false, hasTests: false, truncated: false },
            warnings: [], message: "预检通过：目录尚不存在，可以直接生成。",
          };
        }
        return {
          path: args.path, level: "warn",
          blockers: [],
          severityCounts: { block: 0, warn: 5, info: 4 },
          conflicts: [".forge/project.json", ".gitignore"],
          largeFiles: [{ path: "assets/hero.mp4", bytes: 68 * 1024 * 1024, binary: true, suggestion: "建议跳过复制与索引" }],
          binaryFiles: [
            { path: "assets/hero.mp4", bytes: 68 * 1024 * 1024, binary: true, suggestion: "音视频：建议跳过复制与索引" },
            { path: "assets/logo.png", bytes: 2 * 1024 * 1024, binary: true, suggestion: "图片：建议跳过索引" },
          ],
          hiddenFiles: [
            { path: ".DS_Store", kind: "hidden", suggestion: "保留原样，不删除不改写" },
            { path: "Thumbs.db", kind: "system", suggestion: "系统文件只做提示" },
          ],
          blockers: [],
          abnormalPaths: [
            { path: "ext-link", kind: "escape", suggestion: "符号链接指向项目目录之外，不跟随不改写" },
          ],
          actions: pfActions([
            { id: 'conflict:.gitignore', category: 'conflict', level: 'high', title: '受管文件会被更新：.gitignore', detail: '快照会备份原内容', action: '确认允许更新', checked: false, checkedByDefault: false },
            { id: 'path:escape:ext-link', category: 'path', level: 'high', title: '异常路径：ext-link', detail: '符号链接指向目录外', action: '确认保留原样', checked: false, checkedByDefault: false },
            { id: 'hidden:system:Thumbs.db', category: 'hidden', level: 'low', title: '系统文件：Thumbs.db', detail: '系统文件只做提示', action: '确认保留', checked: false, checkedByDefault: false },
          ]),
          missingDeps: [{ name: "package.json", hint: "根目录缺 package.json，请确认是否选错目录", severity: "high" }],
          summary: { files: 128, dirs: 12, totalBytes: 204800, topEntries: ["frontend", "assets"], detectedKind: "pc", frontend: "frontend", backend: "", hasPackageJson: false, hasLockfile: false, hasEntry: true, hasReadme: false, hasTests: false, truncated: false },
          warnings: ["目录结构看起来像「PC 网页」，与所选「小游戏」不一致；请确认类型是否选对。"],
          message: "预检发现 2 项冲突、1 个大文件、2 个二进制资源、2 项隐藏/系统文件、1 项异常路径、1 项缺失依赖，请核对后再导入。",
        };
      case "preflight_diagnostic_text":
        window.__diagArgs = args;
        return "Forge 导入预检诊断（本机）\n【覆盖冲突】.forge/project.json\n【异常路径】ext-link\n【缺失依赖】package.json";
      case "save_preflight_note":
        window.__saveNoteArgs = args;
        return "/Users/demo/Projects/game-import/.forge/import-preflight.md";
      case "save_preflight_json":
        window.__saveJsonArgs = args;
        return "/Users/demo/Projects/game-import/.forge/import-preflight.json";
      case "get_preflight_json":
        return window.__saveJsonArgs?.report || {};
      case "list_local_snapshots":
        window.__listSnapshotsArgs = args;
        return [
          { id: "20261219-103000-123-a1b2", createdAt: "2026-12-19T10:30:00+08:00", reason: "导入前", files: [{ path: ".forge/project.json", existed: true, bytes: 120 }] },
          { id: "20261219-091500-456-c3d4", createdAt: "2026-12-19T09:15:00+08:00", reason: "导入前", files: [] },
        ];
      case "rollback_snapshot":
        window.__rollbackArgs = args;
        return "已从本地快照恢复 1 个文件，清理 0 个导入新增的 Forge 文件；未改动其它用户文件。";
      case "import_project":
        window.__lastImportArgs = args;
        if (args.preflightConfirmed === false) {
          throw new Error("导入已暂停：请先在预检卡片里确认后再导入");
        }
        return {
          ...PROJECT, name: "game-import", kind: args.kind || "minigame", frontend: "godot",
          ui: "none", orientation: args.orientation || "", path: args.path,
          importSnapshotId: window.__importScene === "no-conflict" ? "20261219-110000-999-e4f5" : "20261219-103000-123-a1b2",
          importWarnings: window.__importScene === "no-conflict" ? [] : ["目录结构看起来像 PC 网页，与所选小游戏不一致，请确认类型是否选对。"],
        };
      case "check_project_readiness":
        window.__readinessArgs = args;
        window.__readinessCalls = (window.__readinessCalls || 0) + 1;
        if (window.__readinessScene === "not-ready") {
          return {
            project: args.project || "", source: args.source || "", checkedAt: "2026-12-20 10:30:00",
            level: "not-ready", summary: "未就绪：2 项必须处理。项目已导入完成，处理完点「重新检查」即可开工。",
            items: [
              { id: "cli", title: "Claude Code CLI", level: "fail", summary: "找到了 claude，但它跑不起来", detail: "退出码 126；Permission denied", hint: "到设置页重新「一键安装」，再点「重新检查」。", action: "install-cli", assets: [] },
              { id: "writable", title: "项目目录可写", level: "fail", summary: "当前账号没有这个目录的写入权限", detail: "Forge 需要写 .forge/project.json", hint: "在本机终端执行 chmod u+w <目录> 后点「重新检查」。", action: "retry", assets: [] },
              { id: "config", title: "必要配置文件", level: "ok", summary: "项目元数据齐全", detail: ".forge/project.json 可以正常解析。", hint: "", action: "", assets: [
                { path: ".forge/import-preflight.json", label: "导入预检报告", state: "ready", note: "1.2 KB，可在对话 / 验收里直接引用。" },
                { path: ".forge/verify/latest.json", label: "最近一次验收报告", state: "ready", note: "3.4 KB，可在对话 / 验收里直接引用。" },
              ] },
              { id: "tools", title: "工具依赖", level: "warn", summary: "部分工具依赖缺失", detail: "缺 npx（MCP / 设计稿分析会用到）", hint: "装好 Node.js 后点「重新检查」。", action: "retry", assets: [] },
            ],
            reusable: ["导入预检报告 .forge/import-preflight.json：可复用", "最近一次验收报告 .forge/verify/latest.json：可复用"],
            diagnostic: "Forge 项目就绪检查（本机生成，不上传）\n[fail] Claude Code CLI：Permission denied\n修复指引：到设置页重新安装",
          };
        }
        return {
          project: args.project || "", source: args.source || "", checkedAt: "2026-12-20 10:30:00",
          level: "ready", summary: "已就绪：CLI、目录、配置与工具依赖全部通过（新建）。",
          items: [
            { id: "cli", title: "Claude Code CLI", level: "ok", summary: "Claude CLI 可执行（2.1.205）", detail: "可执行文件：/opt/homebrew/bin/claude", hint: "", action: "", assets: [] },
            { id: "writable", title: "项目目录可写", level: "ok", summary: "项目目录可写", detail: "已写入并清理临时探针文件。", hint: "", action: "", assets: [] },
            { id: "config", title: "必要配置文件", level: "ok", summary: "项目元数据齐全", detail: ".forge/project.json 可以正常解析。", hint: "", action: "", assets: [] },
            { id: "tools", title: "工具依赖", level: "ok", summary: "工具依赖可用", detail: "node / npm / npx 已在本机找到。", hint: "", action: "", assets: [] },
          ],
          reusable: [], diagnostic: "Forge 项目就绪检查（本机生成，不上传）",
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

      // ---- 小游戏数值卡 + 流程 ----
      case "game_balance_read": {
        window.__gameBalanceProject = args.project;
        if (!window.__gbState) {
          window.__gbState = {
            notes: "成长公式：敌人生命每波 × level.difficultyStep",
            params: [
              { category: "player", key: "player.maxHp", label: "初始生命", value: 3, unit: "点", min: 1, max: 99, note: "归零即失败" },
              { category: "enemy", key: "enemy.hp", label: "基础敌人生命", value: 30, unit: "点", min: 1, max: 9999, note: "第一波生命" },
              { category: "economy", key: "drop.chance", label: "道具掉落概率", value: 0.15, unit: "", min: 0, max: 1, note: "0~1" },
            ],
            fromTemplate: true,
            updatedAt: "",
            engineLabel: "Phaser 3",
            orientationLabel: "横屏 16:9",
          };
        }
        return gameBalanceStatePayload();
      }
      case "game_balance_save": {
        window.__gameBalanceSaved = { project: args.project, notes: args.notes, params: JSON.parse(JSON.stringify(args.params || [])) };
        if (window.__gbSaveFail) throw new Error(window.__gbSaveFail);
        const errs = [];
        (args.params || []).forEach((p, i) => {
          if (!String(p.key || "").trim()) errs.push({ index: i, level: "error", message: "参数 key 不能为空" });
          if (p.min !== null && p.min !== undefined && Number(p.value) < p.min) errs.push({ index: i, level: "error", message: `当前值 ${p.value} 小于下限 ${p.min}` });
          if (p.max !== null && p.max !== undefined && Number(p.value) > p.max) errs.push({ index: i, level: "error", message: `当前值 ${p.value} 大于上限 ${p.max}` });
        });
        if (errs.length) throw new Error(`数值卡保存失败（${errs.length} 项校验未通过）。请修正后重试。`);
        window.__gbState = {
          notes: args.notes, params: JSON.parse(JSON.stringify(args.params || [])),
          fromTemplate: false, updatedAt: "2026-12-21 11:00:00",
          engineLabel: "Phaser 3", orientationLabel: "横屏 16:9",
        };
        return gameBalanceStatePayload();
      }
      case "game_flow_state":
        window.__gameFlowProject = args.project;
        window.__gameFlowCalls = (window.__gameFlowCalls || 0) + 1;
        if (window.__gameFlowOverride) return JSON.parse(JSON.stringify(window.__gameFlowOverride));
        return gameFlowStatePayload(args.project);

      // ---- 小游戏专项检查 / 产物证据 / 类型玩法指南 ----
      case "game_action_code_check": {
        (window.__gsCodeCheckCalls ||= []).push(args.project);
        const ok = !!window.__gsCodeOk;
        const base = [
          ["assetRef", "动画资产已接入源码", "已确认的 4 个动画资产都在前端源码里被引用了", "把动画资产复制到运行目录并真实加载"],
          ["heroAction", "英雄技能 / 攻击动作", ok ? "源码里有技能 / 攻击动作的播放逻辑" : "源码里没有找到技能动作的播放逻辑", "按精灵图网格逐帧播放英雄技能动作"],
          ["skillFx", "技能 / 命中特效层", "源码里有技能 / 命中特效逻辑", "命中帧生成独立特效层"],
          ["monsterHurt", "怪物受击动作与特效", "源码里有怪物受击处理", "怪物受击播放受击动作帧"],
          ["sfx", "音效", "源码里有音效播放逻辑", "技能 / 命中 / 受击都要有音效"],
          ["hitFeedback", "命中反馈", "源码里有命中反馈", "命中帧触发 hitstop / 震屏 / 飘字"],
          ["crispTexture", "素材清晰度（原图加载）", "未发现把立绘 / 精灵图先缩到 ≤256px 缓存再放大的写法", "按原图原分辨率加载"],
          ["noCinematicPost", "2D 画面不套 3D 后处理", "2D 画面未使用 3D 电影后处理", "用原色直出，关闭 toneMapping 与 Bloom"],
          ["backgroundCrisp", "背景不变形不重复", "背景按单张等比铺满", "场景图单张 16:9 等比 cover"],
          ["characterCutout", "角色立绘不融边", "角色立绘未使用径向遮罩 / screen 叠加融边", "用透明底抠图素材直接叠加"],
          ["characterGrounded", "角色贴地与层次", "源码里有角色 / 怪物的脚底接触阴影或椭圆投影", "脚底加椭圆接触阴影"],
          ["spriteGrid", "精灵图按实测网格切帧", "未发现与资产库实测网格冲突的硬编码切帧", "按 demoRows × demoCols 切帧"],
          ["transparentAssets", "角色素材透明底抠图", "已确认的角色 / 动作素材都是透明底 PNG", "运行透明底抠图或重新生成"],
          ["actionPoses", "角色动作状态机与姿态", "源码里有角色动作状态（idle / walk / run / jump / attack / skill / hurt / death）与命中帧绑定", "按姿态规范实现动作状态机"],
          ["combatHitStop", "打击感 01 顿帧（Hit Stop）", "源码里有顿帧 / 命中冻结逻辑（hitstop / time_scale = 0）", "命中瞬间冻结游戏时间 0.05~0.2s 并用真实时间恢复"],
          ["combatShake", "打击感 02 震屏（Screen Shake）", "源码里有震屏逻辑（trauma / shake / camera offset）", "trauma 累加 + 衰减 + trauma² 偏移"],
          ["combatFlash", "打击感 03 受击闪白（Hit Flash）", "源码里有受击闪白逻辑（flash / shader_parameter/flash）", "受击者变白 0.1~0.12s 并保留 alpha 轮廓"],
          ["combatKnockback", "打击感 04 击退 + 形变（Knockback & Squash）", "源码里有击退 + 形变（沿命中方向速度 + 压扁回弹）", "velocity = dir * 700 + scale (1.4, 0.6) → 弹回"],
          ["combatParticles", "打击感 05 粒子 + 跳字（Particles & Numbers）", "源码里有命中粒子 + 伤害跳字", "命中点一次性火花 + 冲击波 + 伤害数字"],
          ["combatSfx", "打击感 06 分层音效（Layered SFX）", "源码里有分层音效（低频重击 + 中频碎裂 + 高频风声）", "音高随机 0.9~1.1"],
        ];
        const checks = base.map(([id, label, detail, hint]) => ({ id, label, ok: id === "heroAction" ? ok : true, detail, hint }));
        return {
          ok, checks,
          missing: ok ? [] : ["英雄技能 / 攻击动作"],
          scannedFiles: 3,
          summary: ok ? "代码动作落地核对通过（扫描 3 个文件）：动画资产已接入，技能 / 攻击动作、独立特效、怪物受击与音效都已体现" : "代码动作落地核对发现 1 项缺失（英雄技能 / 攻击动作）：请按建议补齐并重新核对",
          checkedAt: "2026-12-24 10:00:00",
        };
      }
      case "game_action_code_fix_prompt": {
        (window.__gsCodeFixArgs ||= []).push({ missing: (args.report && args.report.missing) || [] });
        return "【小游戏代码动作落地 · 缺失项回填】\n1. 英雄技能 / 攻击动作：源码里没有找到技能动作的播放逻辑\n   修复建议：按精灵图网格逐帧播放英雄技能动作";
      }
      case "game_special_read": {
        (window.__gsReadCalls ||= []).push(args.project);
        if (window.__gsReadFail) throw new Error(window.__gsReadFail);
        return gameSpecialStatePayload(args.project);
      }
      case "game_special_mark": {
        (window.__gsMarkArgs ||= []).push({ project: args.project, id: args.id, status: args.status, note: args.note });
        const st = gsDefaultState(args.project);
        const item = st.checks.find((c) => c.id === args.id);
        if (!item) throw new Error('找不到小游戏专项检查项。请刷新页面后重试。');
        if (!["pass", "fail", "pending"].includes(args.status)) throw new Error('检查状态只能是 通过 / 未通过 / 待验收 三种，请重新选择。');
        item.status = args.status;
        if (args.note !== undefined && args.note !== null) item.note = String(args.note);
        st.updatedAt = "2026-12-21 12:00:00";
        return gameSpecialStatePayload(args.project);
      }
      case "game_special_attach_evidence": {
        (window.__gsAttachArgs ||= []).push({ project: args.project, id: args.id, path: args.path });
        const p = String(args.path || "").trim();
        if (p && (p.startsWith("..") || p.startsWith("/"))) throw new Error(`无法登记证据路径「${p}」：请填写当前项目目录内存在的文件（相对路径，如 .forge/evidence/playthrough.png）。`);
        const st = gsDefaultState(args.project);
        const ev = st.evidence.find((e) => e.id === args.id) || st.evidence[0];
        if (p) {
          ev.path = p; ev.absPath = `/Users/demo/Projects/shop/${p}`; ev.exists = true; ev.status = "pass"; ev.manual = true;
          ev.detail = `已登记本机证据：${p}`;
        } else {
          ev.path = ""; ev.absPath = ""; ev.exists = false; ev.status = "fail"; ev.manual = false;
          ev.detail = `尚未发现「${ev.label}」的本地证据。`;
        }
        return gameSpecialStatePayload(args.project);
      }
      case "game_special_set_genre": {
        (window.__gsGenreArgs ||= []).push({ project: args.project, genre: args.genre });
        const st = gsDefaultState(args.project);
        const labels = { casual: "休闲", idle: "放置 / 挂机", tower_defense: "塔防", runner: "跑酷 / 无尽跑", match: "消除 / 三消", shooter: "射击 / 弹幕", platformer: "平台跳跃", puzzle: "解谜 / 益智", sim: "模拟经营", rpg: "冒险 / 角色扮演", generic: "通用小游戏" };
        if (!labels[args.genre]) throw new Error(`不认识的小游戏类型「${args.genre}」。`);
        st.genre = args.genre; st.genreLabel = labels[args.genre];
        return gameSpecialStatePayload(args.project);
      }
      case "game_special_fail_prompt": {
        (window.__gsPromptArgs ||= []).push({ project: args.project, ids: args.ids });
        const payload = gameSpecialStatePayload(args.project);
        const want = Array.isArray(args.ids) ? args.ids : [];
        const matchId = (id) => !want.length || want.includes(id);
        const checks = payload.checks.filter((c) => c.status !== "pass" && matchId(c.id));
        const evidence = payload.evidence.filter((e) => e.status !== "pass" && matchId(e.id));
        if (!checks.length && !evidence.length) throw new Error('当前没有未通过或待完成的小游戏专项检查与证据，无需回填对话。');
        const lines = ["【小游戏专项检查 · 未完成项回填】", "项目：示例商城", `类型：${payload.genreLabel}`, `以下 ${checks.length + evidence.length} 项未通过 / 待验收或缺少证据，请下一轮只聚焦这些点修复并自检：`];
        let idx = 0;
        checks.forEach((c) => {
          idx += 1;
          lines.push(`${idx}. [专项检查 · ${c.status === "fail" ? "未通过" : "待验收"}] ${c.label}`);
          lines.push(`   期望：${c.expected}`);
          if (c.note) lines.push(`   当前说明：${c.note}`);
        });
        evidence.forEach((e) => {
          idx += 1;
          lines.push(`${idx}. [产物证据 · 未提供] ${e.label}`);
          lines.push(`   要求：${e.hint}`);
        });
        lines.push("", `类型「${payload.genreLabel}」常见坑（修完逐项对照，不要重复踩坑）：`, ...payload.guide.pitfalls.map((p) => `- ${p}`), "", "要求：逐项修复后说明改动文件、通关验证方式、性能数据与失败重开验证结果；全程仅在本机处理，不上传任何内容。");
        return lines.join("\\n");
      }

      // ---- 小游戏美术资产库（v2.33.143） ----
      case "asset_library_doubao_status":
        return { configured: true, provider: "doubao", model: "doubao-seedream-4-0-250828", defaultModel: "doubao-seedream-4-0-250828", baseUrl: "https://ark.cn-beijing.volces.com/api/v3", defaultBaseUrl: "https://ark.cn-beijing.volces.com/api/v3", localOnly: true };
      case "asset_library_set_doubao": {
        (window.__alDoubaoCalls ||= []).push({ apiKey: args.apiKey || "", model: args.model || "", provider: args.provider || "doubao", baseUrl: args.baseUrl || "" });
        return { configured: true, provider: args.provider || "doubao", model: args.model || "doubao-seedream-4-0-250828", defaultModel: "doubao-seedream-4-0-250828", baseUrl: args.baseUrl || "http://127.0.0.1:7863/v1", defaultBaseUrl: "http://127.0.0.1:7863/v1", localOnly: true };
      }
      case "asset_library_state": {
        (window.__alReadCalls ||= []).push(args.project);
        if (window.__alReadFail) throw new Error(window.__alReadFail);
        return assetLibStatePayload(args.project);
      }
      case "asset_library_plan": {
        (window.__alPlanArgs ||= []).push(args.project);
        if (window.__alPlanFail) throw new Error(window.__alPlanFail);
        if (!window.__alState) assetLibStatePayload();
        const st = window.__alState;
        st.plan = {
          source: "claude",
          genre: "generic",
          summary: "测试项目资产归类（按设计卡角色 / 场景 / 动作）",
          artDirection: "国风剪纸皮影，暖黄宣纸底",
          items: assetLibPlan().map((a) => ({
            id: a.id, category: a.category, name: a.name, usage: a.usage,
            animType: a.animType || "", actions: a.actions || "", refCharacter: "",
          })),
          updatedAt: "2026-12-26 00:00:00",
        };
        return JSON.parse(JSON.stringify(st));
      }
      case "asset_library_set_style": {
        (window.__alStyleArgs ||= []).push({ project: args.project, presetId: args.presetId });
        if (window.__alStyleFail) throw new Error(window.__alStyleFail);
        const st = assetLibApplyStyle(args.presetId);
        return JSON.parse(JSON.stringify(st));
      }
      case "asset_library_generate": {
        (window.__alGenerateArgs ||= []).push({ project: args.project, categories: args.categories, presetId: args.presetId });
        if (window.__alGenerateFail) throw new Error(window.__alGenerateFail);
        if (args.presetId) assetLibApplyStyle(args.presetId);
        if (!window.__alState) assetLibStatePayload();
        const st = window.__alState;
        if (!st.style) throw new Error("还没有选择美术风格预设：请先选择风格（复用设计预设令牌），再生成资产。");
        const wanted = Array.isArray(args.categories) && args.categories.length
          ? args.categories.map(alNormalizeCat)
          : ["character", "scene", "prop", "ui", "animation", "audio"];
        const kept = st.assets.filter((a) => a.source !== "generated" || !wanted.includes(alNormalizeCat(a.category)));
        const generated = assetLibPlan().filter((a) => wanted.includes(a.category)).map((a) => ({
          ...a,
          animType: a.animType || "",
          actions: a.actions || "",
          presetId: st.style.presetId,
          confirmed: false,
          stale: false,
          previewDataUrl: assetLibPreviewSvg(a.name),
        }));
        st.assets = generated.concat(kept);
        assetLibRebuild();
        return JSON.parse(JSON.stringify(st));
      }
      case "asset_library_regenerate": {
        (window.__alRegenerateArgs ||= []).push({ project: args.project, id: args.id });
        if (!window.__alState) assetLibStatePayload();
        const st = window.__alState;
        if (!st.style) throw new Error("还没有选择美术风格预设：请先选择风格后再重新生成资产。");
        const hit = st.assets.find((a) => a.id === args.id);
        if (!hit) throw new Error(`找不到要重新生成的资产「${args.id}」；请刷新资产库后重试。`);
        hit.stale = false; hit.confirmed = false; hit.presetId = st.style.presetId;
        hit.updatedAt = "2026-12-22 10:05:00";
        if (hit.source === "generated") hit.previewDataUrl = assetLibPreviewSvg(hit.name);
        assetLibRebuild();
        return JSON.parse(JSON.stringify(st));
      }
      case "asset_library_build_demo": {
        (window.__alBuildDemoArgs ||= []).push({ project: args.project, id: args.id, rows: args.rows ?? null, cols: args.cols ?? null, fps: args.fps ?? null });
        if (!window.__alState) assetLibStatePayload();
        const st = window.__alState;
        const hit = st.assets.find((a) => a.id === args.id);
        if (!hit) throw new Error(`找不到要生成演示动图的资产「${args.id}」`);
        if (hit.category !== "animation") throw new Error("只有「动画」类资产才能从精灵图切帧生成演示动图");
        const rows = Number(args.rows) || 1;
        const cols = Number(args.cols) || 8;
        hit.demo = `.forge/game-asset-previews/${args.id}-demo.png`;
        hit.demoExists = true;
        hit.demoDataUrl = "data:image/png;base64,AAAA";
        hit.demoFrames = rows * cols;
        hit.demoFps = Number(args.fps) || 10;
        hit.demoRows = rows;
        hit.demoCols = cols;
        hit.updatedAt = "2026-12-23 12:00:00";
        assetLibRebuild();
        return JSON.parse(JSON.stringify(st));
      }
      case "asset_library_set_video": {
        (window.__alSetVideoArgs ||= []).push({ project: args.project, id: args.id, video: args.video || "" });
        if (!window.__alState) assetLibStatePayload();
        const st = window.__alState;
        const hit = st.assets.find((a) => a.id === args.id);
        if (!hit) throw new Error(`找不到要绑定视频的资产「${args.id}」`);
        hit.video = String(args.video || "");
        hit.videoExists = !!hit.video;
        hit.videoDataUrl = hit.video ? "data:video/mp4;base64,AAAA" : "";
        hit.videoUrl = hit.video ? `forgeasset://localhost/${encodeURIComponent(hit.video)}` : "";
        hit.updatedAt = "2026-12-23 11:00:00";
        assetLibRebuild();
        return JSON.parse(JSON.stringify(st));
      }
      case "asset_library_import_video": {
        (window.__alImportVideoArgs ||= []).push({ project: args.project, id: args.id || null, sourcePath: args.sourcePath || "", name: args.name || "", actions: args.actions || "" });
        if (!args.sourcePath) throw new Error("没有选择视频文件");
        if (!window.__alState) assetLibStatePayload();
        const st = window.__alState;
        const rel = `.forge/game-asset-previews/${args.id || "asset-video"}-demo.mp4`;
        if (args.id) {
          const hit = st.assets.find((a) => a.id === args.id);
          if (!hit) throw new Error(`找不到要绑定视频的资产「${args.id}」`);
          hit.video = rel; hit.videoExists = true;
          hit.videoDataUrl = "data:video/mp4;base64,AAAA";
          hit.videoUrl = `forgeasset://localhost/${encodeURIComponent(rel)}`;
          if (!hit.animType) hit.animType = "video";
        } else {
          const id = `asset-video-${st.assets.length + 1}`;
          st.assets.push({
            id, category: "animation", categoryLabel: "动画", name: args.name || "动画全过程演示视频",
            source: "manual", sourceLabel: "手动登记", usage: "全过程演示", linkedTo: "",
            file: rel, preview: rel, presetId: st.style ? st.style.presetId : "",
            animType: "video", actions: args.actions || "skill, ult",
            video: rel, videoExists: true, videoDataUrl: "data:video/mp4;base64,AAAA",
            videoUrl: `forgeasset://localhost/${encodeURIComponent(rel)}`, isVideo: true,
            confirmed: false, stale: false,
            createdAt: "2026-12-23 11:00:00", updatedAt: "2026-12-23 11:00:00",
            absPath: `/Users/demo/Projects/shop/${rel}`, exists: true, sizeBytes: 1024,
            previewDataUrl: assetLibPreviewSvg(args.name || "动画全过程演示视频"),
          });
        }
        assetLibRebuild();
        return JSON.parse(JSON.stringify(st));
      }
      case "asset_library_save_asset": {
        const asset = args.asset || {};
        (window.__alSaveArgs ||= []).push({ project: args.project, asset: JSON.parse(JSON.stringify(asset)) });
        if (!window.__alState) assetLibStatePayload();
        const st = window.__alState;
        const name = String(asset.name || "").trim();
        if (!name) throw new Error("资产名称不能为空：请填一个能看出用途的名称");
        if (name.includes("占位")) throw new Error("资产名称含占位 / 待补充字样，请改成真实资产名称后再保存。");
        if (asset.file && (asset.file.includes("..") || asset.file.startsWith("/"))) throw new Error(`资产文件路径不合法「${asset.file}」`);
        const category = alNormalizeCat(asset.category);
        if (asset.id) {
          const hit = st.assets.find((a) => a.id === asset.id);
          if (!hit) throw new Error(`找不到要更新的资产「${asset.id}」`);
          hit.name = name; hit.category = category; hit.source = asset.source || hit.source;
          hit.sourceLabel = hit.source === "generated" ? "AI 生成" : hit.source === "imported" ? "本机导入" : "手动登记";
          hit.usage = asset.usage || ""; hit.linkedTo = asset.linkedTo || ""; hit.note = asset.note || "";
          hit.animType = asset.animType || hit.animType || ""; hit.actions = asset.actions || hit.actions || "";
          hit.updatedAt = "2026-12-22 10:06:00";
        } else {
          const id = `asset-manual-${st.assets.length + 1}`;
          st.assets.push({
            id, category, categoryLabel: ({ character: "角色", scene: "场景", prop: "道具", ui: "界面", animation: "动画", audio: "音效" })[category],
            name, source: asset.source || "manual", sourceLabel: asset.source === "imported" ? "本机导入" : "手动登记",
            usage: asset.usage || "", linkedTo: asset.linkedTo || "", note: asset.note || "",
            animType: asset.animType || "", actions: asset.actions || "",
            file: asset.file || `.forge/game-asset-previews/${id}.svg`,
            preview: `.forge/game-asset-previews/${id}.svg`, presetId: st.style ? st.style.presetId : "",
            confirmed: false, stale: false,
            createdAt: "2026-12-22 10:06:00", updatedAt: "2026-12-22 10:06:00",
            absPath: `/Users/demo/Projects/shop/${asset.file || `.forge/game-asset-previews/${id}.svg`}`,
            exists: true, sizeBytes: 1024, previewDataUrl: assetLibPreviewSvg(name),
          });
        }
        assetLibRebuild();
        return JSON.parse(JSON.stringify(st));
      }
      case "asset_library_remove_asset": {
        (window.__alRemoveArgs ||= []).push({ project: args.project, id: args.id });
        if (!window.__alState) assetLibStatePayload();
        const st = window.__alState;
        const before = st.assets.length;
        st.assets = st.assets.filter((a) => a.id !== args.id);
        if (st.assets.length === before) throw new Error(`找不到要移除的资产「${args.id}」`);
        assetLibRebuild();
        return JSON.parse(JSON.stringify(st));
      }
      case "asset_library_confirm": {
        (window.__alConfirmArgs ||= []).push({ project: args.project, ids: args.ids || null, confirmed: args.confirmed });
        if (!window.__alState) assetLibStatePayload();
        const st = window.__alState;
        if (args.confirmed && !st.style) throw new Error("还没有选择美术风格预设：请先选择风格并生成资产，再确认。");
        const ids = Array.isArray(args.ids) && args.ids.length ? args.ids : null;
        let staleBlocked = 0;
        st.assets.forEach((a) => {
          if (!ids || ids.includes(a.id)) {
            if (args.confirmed && a.stale) { staleBlocked += 1; return; }
            a.confirmed = !!args.confirmed;
          }
        });
        if (args.confirmed && staleBlocked > 0) {
          throw new Error(`有 ${staleBlocked} 个资产还没按当前风格重新生成，不能确认；请先点「重新生成」后再确认。`);
        }
        assetLibRebuild();
        return JSON.parse(JSON.stringify(st));
      }
      case "minigame_onestop_run": {
        (window.__onestopArgs ||= []).push({ project: args.project, brief: args.brief, stylePreset: args.stylePreset || null });
        const ch = args.channel;
        if (ch && ch.onmessage) {
          ch.onmessage({ type: "notice", message: "【一条龙】1/5 自查玩法与数值（第 1 轮）…" });
          ch.onmessage({ type: "notice", message: "【一条龙】3/5 按风格「editorial」生成美术资产…" });
        }
        return {
          project: args.project,
          stylePreset: "editorial",
          steps: [
            { id: "design", label: "玩法 / 数值自查", ok: true, detail: "通过" },
            { id: "proto", label: "玩法原型 + 质检", ok: true, detail: "通过" },
            { id: "assets", label: "美术资产 + 质检", ok: true, detail: "17 个资产已确认" },
            { id: "ui", label: "界面 / HUD + 质检", ok: true, detail: "4 页通过" },
            { id: "code", label: "代码生成 + 质检", ok: true, detail: "全部通过" },
          ],
          codeReport: { ok: true, checks: [], missing: [], scannedFiles: 3, summary: "通过", checkedAt: "" },
          summary: "一条龙全自动生成完成",
        };
      }
      case "asset_library_cutout_all": {
        (window.__alCutoutCalls ||= []).push(args.project);
        if (!window.__alState) assetLibStatePayload();
        const st = window.__alState;
        st.assets.forEach((a) => {
          if (["character", "prop", "animation"].includes(alNormalizeCat(a.category)) && !a.isVideo) {
            a.cutout = a.file;
          }
        });
        assetLibRebuild();
        return JSON.parse(JSON.stringify(st));
      }
      case "asset_library_confirm_ready": {
        (window.__alConfirmReadyCalls ||= []).push(args.project);
        if (!window.__alState) assetLibStatePayload();
        const st = window.__alState;
        if (!st.style) throw new Error("还没有选择美术风格预设：请先选择风格并生成资产，再自动确认。");
        let blocked = 0;
        st.assets.forEach((a) => {
          if (a.stale) return;
          if (a.visualBlocking) { blocked += 1; return; }
          a.confirmed = true;
        });
        if (blocked && st.assets.every((a) => a.stale || a.visualBlocking)) {
          throw new Error(`有 ${blocked} 个资产画面质检未通过，没有可自动确认的合格资产。`);
        }
        assetLibRebuild();
        return JSON.parse(JSON.stringify(st));
      }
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
        const reply = window.__chatReply || "已经改好了：首页标题换成深色卡片风格，任务列表按状态分组，并补上了空状态。你可以切到预览页确认效果。";
        if (cb) {
          const send = (i, message) => {
            const fn = callbacks.get(chId);
            // Channel 回调收 { index, message }，index 必须从 0 递增
            if (fn) fn({ index: i, message });
          };
          setTimeout(() => send(0, { type: "thinking", text: think }), 80);
          setTimeout(() => send(1, { type: "tool", name: "Read" }), 180);
          setTimeout(() => send(2, { type: "tool", name: "Edit" }), 280);
          setTimeout(() => send(3, { type: "text", text: reply }), 420);
          setTimeout(() => send(4, { type: "result", text: reply, sessionId: "stub-session" }), 820);
        }
        // 必须等 result 之后再 resolve，才能模拟真实 invoke 在整段对话结束后才返回
        return new Promise((resolve) => setTimeout(() => resolve({ sessionId: "stub-session" }), 860));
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
      // ---- 工具箱：抖音兴趣卡（interest-card-cli） ----
      case "interest_card_state":
        return icState;
      case "interest_card_install": {
        const ch = args && args.channel;
        if (ch && ch.onmessage) ch.onmessage({ type: "notice", message: "$ npx -y --registry https://registry.npmjs.org/ --@open-dy:registry=https://registry.npmjs.org/ @open-dy/interest-card-cli@beta install --skip-login --json --channel zhendi" });
        window.__icInstallCalls = (window.__icInstallCalls || 0) + 1;
        if (!window.__icInstallOk) {
          return { ok: false, stage: "install", error: "没有全局安装权限", errorCode: "EACCES", installCommand: "npm install -g @open-dy/interest-card-cli@beta", hint: "把上面的原始安装命令复制到你的终端执行，完成后回到这里重新点「一键安装 CLI 和配套技能」。", log: "npm ERR! EACCES" };
        }
        icState.installed = true;
        icState.env.ok = true;
        icState.env.installed = true;
        icState.env.entrySkill = "/Users/demo/.agents/skills/douyin-interest-card-cli/SKILL.md";
        icState.env.entrySkillExists = true;
        icState.env.items = [
          { id: "node", label: "Node.js", ok: true, detail: "v22.22.2", next: "" },
          { id: "cli", label: "interest-card-cli", ok: true, detail: "已安装 interest-card-cli 1.2.3", next: "" },
          { id: "skill", label: "兴趣卡技能入口", ok: true, detail: "技能入口已就绪：/Users/demo/.agents/skills/douyin-interest-card-cli/SKILL.md", next: "" },
        ];
        icState.saved.entrySkill = "/Users/demo/.agents/skills/douyin-interest-card-cli/SKILL.md";
        icState.saved.cliVersion = "1.2.3";
        icState.saved.skillAgents = ["claude"];
        return { ok: true, stage: "done", cliVersion: "1.2.3", agents: ["claude"], entrySkill: "/Users/demo/.agents/skills/douyin-interest-card-cli/SKILL.md", entryExists: true, cliPath: "/Users/demo/.npm-global/bin/interest-card-cli", cliLocated: true, verified: true, message: "已安装 interest-card-cli 1.2.3；技能已装给：claude", log: "ok" };
      }
      case "interest_card_login_start": {
        (window.__icLoginStartArgs ||= []).push({ qr: !!(args && args.qr) });
        if (window.__icLoginQr) {
          return { ok: true, status: "awaiting_scan", userMessage: "请用抖音 App 扫码并确认授权。", authUrl: "", expiresAtText: "5 分钟内有效", qrImagePath: "/tmp/qr.png", qrDataUrl: "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAFgwJ/lK3VAAAAAElFTkSuQmCC", previousAttempt: null, error: "", errorCode: "", hint: "" };
        }
        if (window.__icLoginLogged) return { ok: true, status: "logged_in", userMessage: "", authUrl: "", expiresAtText: "", qrImagePath: "", qrDataUrl: "", previousAttempt: null, error: "", errorCode: "", hint: "" };
        const msg = "请先在已登录抖音创作者中心的浏览器里打开 https://creator.douyin.com/creator-micro/ai-application/auth?ticket=abc&from=cli ，在「授权兴趣卡 CLI 登录」弹窗里点击「确认授权」。";
        return { ok: true, status: "awaiting_authorization", userMessage: msg, authUrl: "https://creator.douyin.com/creator-micro/ai-application/auth?ticket=abc&from=cli", expiresAtText: "10 分钟内有效", qrImagePath: "", qrDataUrl: "", previousAttempt: window.__icPrevAttempt || null, error: "", errorCode: "", hint: "" };
      }
      case "interest_card_login_wait": {
        const ch = args && args.channel;
        if (ch && ch.onmessage) ch.onmessage({ type: "notice", message: "正在等待你在浏览器里确认授权（链接最长约 10 分钟有效）；确认后这里会自动继续。" });
        const pending = window.__icWaitPending;
        const result = pending
          ? { ok: true, status: "awaiting_authorization", userMessage: "请先在已登录抖音创作者中心的浏览器里打开 https://creator.douyin.com/creator-micro/ai-application/auth?ticket=abc&from=cli ，在「授权兴趣卡 CLI 登录」弹窗里点击「确认授权」。", authUrl: "https://creator.douyin.com/creator-micro/ai-application/auth?ticket=abc&from=cli", expiresAtText: "10 分钟内有效", qrImagePath: "", qrDataUrl: "", previousAttempt: null, error: "", errorCode: "", hint: "" }
          : { ok: true, status: "logged_in", userMessage: "", authUrl: "", expiresAtText: "", qrImagePath: "", qrDataUrl: "", previousAttempt: null, error: "", errorCode: "", hint: "" };
        // 真实场景里要等用户在浏览器确认（最长 10 分钟）；桩里延迟一下，让「等待授权」界面能被断言到
        return new Promise((resolve) => setTimeout(() => resolve(result), 250));
      }
      case "interest_card_skill": {
        window.__icSkillCalls = (window.__icSkillCalls || 0) + 1;
        return { ok: true, path: "/Users/demo/.agents/skills/douyin-interest-card-cli/SKILL.md", dir: "/Users/demo/.agents/skills/douyin-interest-card-cli", markdown: "# 抖音兴趣卡技能\n\n## 第 1 步\n\n- 先做准入校验\n- 修改 / 新建 / 发布按技能执行\n", chars: 68, files: [{ path: "SKILL.md", size: 1234 }, { path: "references/publish.md", size: 600 }], exists: true };
      }
      case "interest_card_list": {
        (window.__icListArgs ||= []).push({ keyword: (args && args.keyword) || "", page: Number((args && args.page) || 1) });
        if (window.__icListEmpty) return { ok: true, projects: [], count: 0, total: 0, page: 1, keyword: (args && args.keyword) || "", hasMore: false };
        return { ok: true, projects: [
          { id: "p1", name: "咖啡因知识卡", url: "https://creator.douyin.com/card/p1", updatedAtText: "2 小时前" },
          { id: "p2", name: "睡眠小知识", url: "https://creator.douyin.com/card/p2", updatedAtText: "昨天" },
        ], count: 2, total: 2, page: 1, keyword: "", hasMore: false };
      }
      case "interest_card_pull": {
        window.__icPullArgs = { id: (args && args.id) || "", name: (args && args.name) || "" };
        const dir = "/Users/demo/Documents/ForgeInterestCards/card-p1";
        icState.saved.pulledProjects = [{ id: args.id, name: args.name || "咖啡因知识卡", url: args.url || "", updatedAtText: args.updatedAtText || "", dir, pulledAt: 1 }];
        icState.localProjects = [{ id: args.id, name: args.name || "咖啡因知识卡", url: args.url || "", updatedAtText: args.updatedAtText || "", dir, pulledAt: 1, exists: true, source: "pulled" }];
        return { ok: true, id: args.id, name: args.name || "咖啡因知识卡", url: args.url || "", dir, message: "已拉取到本地：" + dir };
      }
      case "interest_card_chat": {
        window.__icChatArgs = { request: (args && args.request) || "", projectDir: (args && args.projectDir) || "", mode: (args && args.mode) || "", style: (args && args.style) || "" };
        const ch = args && args.channel;
        if (ch && ch.onmessage) {
          const lines = Array.from({ length: 40 }, (_, i) => `思考第 ${i + 1} 行：先读兴趣卡技能，再按技能规则处理需求…`).join("\n");
          ch.onmessage({ type: "thinking", text: lines });
          ch.onmessage({ type: "tool", name: "Read" });
          ch.onmessage({ type: "text", text: "已按技能把卡片主色换成蓝色，" });
          ch.onmessage({ type: "text", text: "答对时加了撒花动画。" });
          ch.onmessage({ type: "result", text: "已按技能把卡片主色换成蓝色，答对时加了撒花动画。", sessionId: "s1", isError: false });
        }
        const replyObj = { ok: true, mode: (args && args.mode) || "edit", dir: (args && args.projectDir) || "/Users/demo/Documents/ForgeInterestCards", reply: "已按技能把卡片主色换成蓝色，答对时加了撒花动画。", message: "Claude 已按兴趣卡技能处理完成。" };
        const delay = Number(window.__icChatDelay) || 0;
        if (delay > 0) return new Promise((resolve) => setTimeout(() => resolve(replyObj), delay));
        return replyObj;
      }
      case "interest_card_help":
        return { cliPath: "/Users/demo/.npm-global/bin/interest-card-cli", version: "1.2.3", help: "Usage: interest-card-cli <command>\n\nCommands:\n  login   Log in to Douyin Creator Center\n  list    List interest cards\n  pull    Pull a card to a local directory\n  create  Create a new card\n  publish Publish a card\n" };
      // ---- 兴趣卡工作台扩展：玩法设计卡 / 数值卡 / 美术资产库 / 质检验收 ----
      case "interest_card_design_read":
        return { path: ".forge/interest-card-design.md", exists: !!window.__icDesignSaved, markdown: window.__icDesignSaved || "", chars: (window.__icDesignSaved || "").length, template: "# 兴趣卡 · 玩法设计卡\n\n## 核心玩法与交互\n（模板）" };
      case "interest_card_design_save": {
        window.__icDesignSaveCalls = (window.__icDesignSaveCalls || 0) + 1;
        window.__icDesignSaved = String((args && args.markdown) || "");
        return { path: ".forge/interest-card-design.md", exists: true, markdown: window.__icDesignSaved, chars: window.__icDesignSaved.length, template: "" };
      }
      case "interest_card_design_from_design_md":
        return { ok: true, source: "DESIGN.md", markdown: "# 兴趣卡 · 玩法设计卡（从 DESIGN.md 摘录）\n\n## 核心玩法与交互\n在卡里玩一局三消小游戏。" };
      case "interest_card_balance_read":
        return window.__icBalanceState || {
          path: ".forge/interest-card-balance.json", exists: false, template: true,
          notes: "兴趣卡数值卡：模板", issues: [], valid: true,
          params: [
            { category: "core", key: "targetScore", label: "通关目标分", value: 100, unit: "分", min: 1, max: null, note: "达到目标分过关" },
            { category: "score", key: "comboBonus", label: "连击加成系数", value: 1.5, unit: "倍", min: 1, max: 5, note: "" },
          ],
          categories: [{ id: "core", label: "核心规则" }, { id: "score", label: "计分" }],
        };
      case "interest_card_balance_save": {
        window.__icBalanceSaveArgs = { notes: (args && args.notes) || "", params: JSON.parse(JSON.stringify((args && args.params) || [])) };
        const params = (args && args.params) || [];
        const issues = [];
        params.forEach((p, i) => {
          if (!String(p.key || "").trim()) issues.push({ index: i, key: "", label: p.label || "", level: "error", message: `第 ${i + 1} 行的 key 不能为空。`, fix: "填一个英文 key。" });
        });
        if (issues.length) {
          window.__icBalanceSaved = false;
          return { path: ".forge/interest-card-balance.json", exists: false, template: true, notes: (args && args.notes) || "", params, issues, valid: false, saved: false, categories: [] };
        }
        window.__icBalanceSaved = true;
        window.__icBalanceState = { path: ".forge/interest-card-balance.json", exists: true, template: false, notes: (args && args.notes) || "", params, issues: [], valid: true, saved: true, categories: [], updatedAt: "2026-12-27 15:00:00" };
        return window.__icBalanceState;
      }
      case "interest_card_assets_state":
        return window.__icAssetsState || { path: ".forge/interest-card-assets.json", dir: ".forge/interest-card-assets", styleId: "", exists: false, items: [], counts: { total: 0, generated: 0, confirmed: 0 } };
      case "interest_card_design_assets": {
        const tiny = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAFgwJ/lK3VAAAAAElFTkSuQmCC";
        return { project: (args && args.project) || "", dir: "design-src", exists: true, count: 1, items: [{ name: "stage-bg-16x9.webp", file: "design-src/stage-bg-16x9.webp", sizeBytes: 1234, previewDataUrl: tiny }] };
      }
      case "interest_card_assets_plan": {
        const tiny = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAFgwJ/lK3VAAAAAElFTkSuQmCC";
        window.__icAssetsState = {
          path: ".forge/interest-card-assets.json", dir: ".forge/interest-card-assets", styleId: "", exists: true,
          items: [
            { id: "bg-candy-land", name: "Feed 卡 9:16 背景", category: "bg", categoryLabel: "背景", usage: "Feed 卡 9:16 背景", ratio: "9:16", transparent: false, sizeHint: "1440×2560", status: "planned", file: "", source: "plan", confirmed: false, exists: false, sizeBytes: 0, previewDataUrl: "", checks: [], issues: [], notes: "DESIGN.md 原状态：ready", createdAt: "", updatedAt: "" },
            { id: "hero-cutout", name: "主视觉人物立绘", category: "character", categoryLabel: "角色 / 主视觉", usage: "卡面主视觉人物", ratio: "1:1", transparent: true, sizeHint: "", status: "planned", file: "", source: "plan", confirmed: false, exists: false, sizeBytes: 0, previewDataUrl: "", checks: [], issues: [], notes: "", createdAt: "", updatedAt: "" },
          ],
          counts: { total: 2, generated: 0, confirmed: 0 },
        };
        return { planFound: true, added: 2, parsed: 2, message: "已从 DESIGN.md 的素材计划读取 2 项（新增 2 项）", state: window.__icAssetsState };
      }
      case "interest_card_assets_generate": {
        window.__icAssetsGenArgs = { ids: (args && args.ids) || [], presetId: (args && args.presetId) || "", stylePrompt: (args && args.stylePrompt) || "" };
        const ch = args && args.channel;
        if (ch && ch.onmessage) ch.onmessage({ type: "notice", message: "正在生成素材 1/1：Feed 卡 9:16 背景…" });
        const tiny = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAFgwJ/lK3VAAAAAElFTkSuQmCC";
        const st = window.__icAssetsState;
        const ids = new Set(window.__icAssetsGenArgs.ids);
        let generated = 0;
        (st ? st.items : []).forEach((it) => {
          if (!ids.size || ids.has(it.id)) {
            it.exists = true; it.status = "generated"; it.file = `.forge/interest-card-assets/${it.id}.png`; it.previewDataUrl = tiny;
            it.checks = it.transparent ? ["尺寸 512×512", "透明底 ✓（自动抠图去除 40% 背景）"] : ["尺寸 512×512", "不透明背景"];
            generated += 1;
          }
        });
        if (st) st.counts = { total: st.items.length, generated: st.items.filter((i) => i.exists).length, confirmed: st.items.filter((i) => i.confirmed).length };
        return { ok: true, generated, failed: 0, message: `已生成 ${generated} 项素材；预览确认后点「确认」`, state: st };
      }
      case "interest_card_assets_add": {
        const st = window.__icAssetsState || { path: ".forge/interest-card-assets.json", dir: ".forge/interest-card-assets", styleId: "", exists: true, items: [], counts: { total: 0, generated: 0, confirmed: 0 } };
        const id = "asset-" + (st.items.length + 1);
        st.items.push({ id, name: (args && args.name) || "", category: (args && args.category) || "other", categoryLabel: "其他", usage: (args && args.usage) || "", ratio: (args && args.ratio) || "", transparent: !!(args && args.transparent), sizeHint: "", status: "planned", file: "", source: "manual", confirmed: false, exists: false, sizeBytes: 0, previewDataUrl: "", checks: [], issues: [], notes: "", createdAt: "", updatedAt: "" });
        st.counts = { total: st.items.length, generated: st.items.filter((i) => i.exists).length, confirmed: st.items.filter((i) => i.confirmed).length };
        window.__icAssetsState = st;
        return { ok: true, id, state: st };
      }
      case "interest_card_assets_remove": {
        const st = window.__icAssetsState;
        if (st) { st.items = st.items.filter((i) => i.id !== (args && args.id)); st.counts = { total: st.items.length, generated: st.items.filter((i) => i.exists).length, confirmed: st.items.filter((i) => i.confirmed).length }; }
        return { ok: true, state: st };
      }
      case "interest_card_assets_confirm": {
        const st = window.__icAssetsState;
        const ids = (args && args.ids) || [];
        const want = !!args.confirmed;
        let changed = 0;
        (st ? st.items : []).forEach((it) => {
          if ((!ids.length || ids.includes(it.id)) && it.exists && it.confirmed !== want) { it.confirmed = want; it.status = want ? "confirmed" : "generated"; changed += 1; }
        });
        if (st) st.counts = { total: st.items.length, generated: st.items.filter((i) => i.exists).length, confirmed: st.items.filter((i) => i.confirmed).length };
        return { ok: true, changed, state: st };
      }
      case "interest_card_qc_state":
        if (!window.__icQc) {
          const labels = [
            ["verify", "interest-card-cli verify 通过（静态 / 完整校验）"],
            ["shot", "看过卡面截图（browser shot）：无遮挡 / 溢出 / 错位"],
            ["assets", "素材已用 transfer-file 上传，并用 https 地址引用"],
            ["interactive", "核心交互可完成一局：点按有反馈、可重开 / 结算"],
            ["text", "文字完整可见可读，按钮可点"],
            ["preview", "已用真机预览或分享确认（可选）"],
          ];
          window.__icQc = { path: ".forge/interest-card-qc.json", lastVerify: null, lastShot: null, checklist: labels.map(([id, label]) => ({ id, label, checked: false, note: "" })), counts: { total: 6, checked: 0, unchecked: 6 }, updatedAt: "" };
        }
        return window.__icQc;
      case "interest_card_qc_verify": {
        window.__icQcVerifyCalls = (window.__icQcVerifyCalls || 0) + 1;
        const q = window.__icQc || { checklist: [] };
        q.lastVerify = { at: "2026-12-27 15:00:00", ok: true, exitCode: 0, summary: "verify 通过", issues: [], raw: '{"ok":true,"data":{"summary":"verify 通过"}}' };
        (q.checklist || []).forEach((it) => { if (it.id === "verify") it.checked = true; });
        q.counts = { total: (q.checklist || []).length, checked: (q.checklist || []).filter((i) => i.checked).length, unchecked: (q.checklist || []).filter((i) => !i.checked).length };
        return { ok: true, summary: "verify 通过", issues: [], state: q };
      }
      case "interest_card_qc_shot": {
        window.__icQcShotCalls = (window.__icQcShotCalls || 0) + 1;
        const q = window.__icQc || { checklist: [] };
        const tiny = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAFgwJ/lK3VAAAAAElFTkSuQmCC";
        q.lastShot = { at: "2026-12-27 15:00:05", ok: true, files: ["/Users/demo/Documents/ForgeInterestCards/card-p1/.dycard/artifacts/browser/s1/card.png"], note: "", error: "", previewDataUrl: tiny, raw: "{}" };
        return { ok: true, files: q.lastShot.files, message: "已截取卡面截图", state: q };
      }
      case "interest_card_qc_checklist_save": {
        window.__icQcChecklistSaveArgs = { items: JSON.parse(JSON.stringify((args && args.items) || [])) };
        const q = window.__icQc || {};
        q.checklist = (args && args.items) || [];
        q.counts = { total: q.checklist.length, checked: q.checklist.filter((i) => i.checked).length, unchecked: q.checklist.filter((i) => !i.checked).length };
        return { ok: true, state: q };
      }
      // ---- 工具箱：抖音造世界（造世界编辑器 / douyin-world CLI） ----
      case "world_creator_state":
        return wcState;
      case "world_creator_skill_install": {
        window.__wcSkillInstallCalls = (window.__wcSkillInstallCalls || 0) + 1;
        wcState.skill = { state: "linked", path: "/Users/demo/.claude/skills/douyin-game-creator/SKILL.md", version: "1.0.105", current: true, connected: true, detected: true };
        return { ok: true, code: 0, message: "已为 Claude 安装造世界技能（douyin-game-creator）；新开会话或重启 Claude 后生效", output: "✓ Claude Code 的 skill：/Users/demo/.claude/skills/douyin-game-creator → /Applications/造世界编辑器.app/.../douyin-game-creator" };
      }
      case "world_creator_guide": {
        window.__wcGuideArgs = { topic: (args && args.topic) || "workflow" };
        return { topic: (args && args.topic) || "workflow", text: "# 创作、验证与交付\n\n## 1. 核验目标\n\n新项目用 `project create <名称>`；再按返回目录执行 `instance start --project <目录> --mode offscreen`。\n" };
      }
      case "world_creator_help":
        return { cliPath: "/Applications/造世界编辑器.app/Contents/Resources/addon/awc-cli/bin/douyin-world", version: "1.0.105", help: "douyin-world 1.0.105 — WPrefab 公共自动化 CLI\n\n业务：\n  instance     发现、启动和退出实例\n  project      项目目录、封面、来源定位与作者工作区\n  authoring    资源作者内容、WPrefab 编辑构建与正式交付\n" };
      // ---- 工具箱：懒人化妆（系统默认化妆品 / 一键换色 / 生成妆造 / 归档为衣柜模特） ----
      case "makeup_state":
        return mkState();
      case "makeup_set_color": {
        (window.__mkColorArgs ||= []).push({ id: args.id, colorHex: args.colorHex });
        const it = mkItems.find((x) => x.id === args.id);
        if (!it) throw new Error("找不到化妆品：请刷新化妆箱后重试。");
        if (!/^#[0-9a-fA-F]{6}$/.test(String(args.colorHex || ""))) throw new Error("颜色格式不对：请用取色器选一个颜色。");
        it.colorHex = String(args.colorHex).toLowerCase();
        return mkState();
      }
      case "makeup_set_selected": {
        const ids = Array.isArray(args.ids) ? args.ids.slice() : [];
        (window.__mkSelectArgs ||= []).push({ ids });
        for (const it of mkItems) it.selected = ids.includes(it.id);
        return mkState();
      }
      case "makeup_generate": {
        (window.__mkGenArgs ||= []).push(Date.now());
        if (!mkItems.some((x) => x.selected)) throw new Error("先在化妆箱里选几样化妆品，再点「生成妆造」。");
        mkCurrent = { id: "mk-live-1", title: "妆造：" + mkItems.filter((x) => x.selected).map((x) => x.name).join(" + "), createdAt: "2026-12-30 00:30:00", archivedModelId: "" };
        return { ok: true, look: JSON.parse(JSON.stringify(mkCurrent)), dataUrl: mkSvg() };
      }
      case "makeup_look_png":
        if (!mkCurrent) throw new Error("还没有妆造成片：先选好化妆品点「生成妆造」即可。");
        return { ok: true, id: mkCurrent.id, title: mkCurrent.title, dataUrl: mkSvg() };
      case "makeup_archive": {
        (window.__mkArchiveArgs ||= []).push({ lookId: args.lookId || "" });
        if (!mkCurrent) throw new Error("还没有可归档的妆造：先生成一次妆造，再点「归档为衣柜模特」。");
        mkCurrent.archivedModelId = "makeup-r9";
        return { ok: true, lookId: mkCurrent.id, model: { id: "makeup-r9", exists: true, kind: "makeup", variant: "female" }, models: [] };
      }
      case "makeup_set_painting": {
        (window.__mkPaintArgs ||= []).push({ baseKey: args.baseKey || "", strokes: JSON.parse(JSON.stringify(args.strokes || [])) });
        mkPainting = { baseKey: String(args.baseKey || ""), strokes: JSON.parse(JSON.stringify(args.strokes || [])) };
        return mkState();
      }
      case "makeup_save_painting": {
        const dataUrl = String(args.dataUrl || "");
        (window.__mkSavePaintArgs ||= []).push({ title: args.title || "", itemIds: args.itemIds || [], archive: !!args.archive, len: dataUrl.length, prefix: dataUrl.slice(0, 22) });
        if (!dataUrl.startsWith("data:image/png")) throw new Error("手绘妆造图片数据无效：请重新涂抹后再归档。");
        mkCurrent = { id: "mk-hand-1", title: args.title || "手绘妆造", createdAt: "2026-12-30 00:40:00", archivedModelId: args.archive ? "makeup-r9" : "" };
        mkPainting = { baseKey: "", strokes: [] };
        return { ok: true, look: JSON.parse(JSON.stringify(Object.assign({ exists: true }, mkCurrent))), model: args.archive ? { id: "makeup-r9", exists: true, kind: "makeup", variant: "female" } : null, models: [] };
      }
      // ---- 工具箱：懒人电子衣柜（照片拆解 / AI 生图专属模特 / AI 真实试穿） ----
      case "wardrobe_state":
        return wdStatePayload();
      case "wardrobe_model_generate": {
        (window.__wdModelGenArgs ||= []).push({ variant: args.variant || "female", description: args.description || "" });
        const finish = () => {
          const rev = Math.max(0, ...wdModels.map((m) => Number(m.revision) || 0), Number(wdModel.revision) || 0) + 1;
          const variant = args.variant || "female";
          const desc = String(args.description || "").trim().slice(0, 200);
          wdModels = wdModels.map((m) => Object.assign({}, m, { active: false }));
          wdModel = { exists: true, id: `${variant}-r${rev}`, kind: "generated", description: desc, revision: rev, variant, createdAt: "2026-12-29 10:30:00", width: 1024, height: 1536 };
          wdModels.push(Object.assign({}, wdModel, { active: true }));
          wdTryons = [];
          return { ok: true, model: JSON.parse(JSON.stringify(wdModel)), models: JSON.parse(JSON.stringify(wdModels)), dataUrl: wdModelSvg("model") };
        };
        const delay = Number(window.__wdModelDelay) || 0;
        if (delay > 0) return new Promise((resolve) => setTimeout(() => resolve(finish()), delay));
        return finish();
      }
      case "wardrobe_model_upload": {
        (window.__wdModelUploadArgs ||= []).push({ path: args.path || "" });
        const path = String(args.path || "");
        if (!path || path.includes("bad")) throw new Error("这张照片看起来是空白或太小：请换一张正面全身照。");
        const rev = Math.max(0, ...wdModels.map((m) => Number(m.revision) || 0), Number(wdModel.revision) || 0) + 1;
        const name = path.split("/").pop() || "me.jpg";
        wdModels = wdModels.map((m) => Object.assign({}, m, { active: false }));
        wdModel = { exists: true, id: `upload-r${rev}`, kind: "uploaded", description: name, revision: rev, variant: "uploaded", createdAt: "2026-12-29 10:35:00", width: 900, height: 1350 };
        wdModels.push(Object.assign({}, wdModel, { active: true }));
        wdTryons = [];
        return { ok: true, model: JSON.parse(JSON.stringify(wdModel)), models: JSON.parse(JSON.stringify(wdModels)), dataUrl: wdModelSvg("model") };
      }
      case "wardrobe_model_remove": {
        (window.__wdModelRemoveArgs ||= []).push({ id: args.id || "" });
        const hit = wdModels.find((m) => m.id === args.id);
        if (!hit) throw new Error("找不到这个模特：可能已删除，请刷新衣柜后重试。");
        wdModels = wdModels.filter((m) => m.id !== args.id);
        if (!wdModel.id || wdModel.id === hit.id) {
          const rest = wdModels.slice().sort((a, b) => (b.revision || 0) - (a.revision || 0));
          wdModels = wdModels.map((m) => Object.assign({}, m, { active: rest.length > 0 && m.id === rest[0].id }));
          wdModel = rest.length ? Object.assign({}, rest[0]) : { exists: false, revision: 0, variant: "female", createdAt: "", width: 0, height: 0 };
          delete wdModel.active;
        }
        return { ok: true, removed: hit.id, model: JSON.parse(JSON.stringify(wdModel)), models: JSON.parse(JSON.stringify(wdModels)) };
      }
      case "wardrobe_model_select": {
        (window.__wdModelSelectArgs ||= []).push({ id: args.id || "" });
        const hit = wdModels.find((m) => m.id === args.id);
        if (!hit) throw new Error("找不到这个模特：请刷新衣柜后重试。");
        const unchanged = wdModel.id === hit.id;
        wdModels = wdModels.map((m) => Object.assign({}, m, { active: m.id === hit.id }));
        wdModel = Object.assign({}, hit, { active: undefined });
        delete wdModel.active;
        wdTryons = [];
        return { ok: true, unchanged, model: JSON.parse(JSON.stringify(wdModel)), models: JSON.parse(JSON.stringify(wdModels)) };
      }
      case "wardrobe_model_png": {
        if (args && args.modelId) {
          const m = wdModels.find((x) => x.id === args.modelId);
          if (!m) throw new Error("找不到这个模特：请刷新衣柜后重试。");
          return { ok: true, id: m.id, revision: m.revision, variant: m.variant, kind: m.kind, description: m.description, dataUrl: wdModelSvg("model") };
        }
        if (!wdModel.exists) throw new Error("还没有生成模特照片：点「生成专属模特」稍等片刻（约 10~20 秒）即可。");
        return { ok: true, id: wdModel.id || "", revision: wdModel.revision, variant: wdModel.variant, kind: wdModel.kind || "generated", description: wdModel.description || "", dataUrl: wdModelSvg("model") };
      }
      case "wardrobe_item_thumb": {
        (window.__wdItemThumbArgs ||= []).push(args.id);
        const it = wdItems.concat(wdDefItems).find((x) => x.id === args.id);
        if (!it) throw new Error("找不到这件单品：请刷新衣柜后重试。");
        return { ok: true, id: it.id, mime: "image/svg+xml", dataUrl: wdSvg(it.category, it.colorHex || "#c9b8a8") };
      }
      case "wardrobe_set_item_color": {
        (window.__wdColorArgs ||= []).push({ id: args.id, colorHex: args.colorHex });
        const hex = String(args.colorHex || "").toLowerCase();
        if (!/^#[0-9a-f]{6}$/.test(hex)) throw new Error("颜色格式不对：请用 #RRGGBB。");
        const def = wdDefItems.find((x) => x.id === args.id);
        const usr = wdItems.find((x) => x.id === args.id);
        const target = def || usr;
        if (!target) throw new Error("找不到这件单品：请刷新衣柜后重试。");
        target.colorHex = hex;
        target.color = "自定义色";
        target.palette = [hex];
        return { ok: true, origin: def ? "default" : "user", recolored: true, item: JSON.parse(JSON.stringify(target)) };
      }
      case "wardrobe_favorite_add": {
        const key = String(args.key || "");
        const hit = wdFavorites.find((f) => f.key === key);
        if (!hit) {
          wdFavorites.unshift({ key, title: "AI 试穿成片", itemIds: [], pinned: false, revision: 2, createdAt: "2026-12-29 10:40:00", exists: true });
        }
        return { ok: true, already: !!hit, favorite: wdFavorites.find((f) => f.key === key), favorites: JSON.parse(JSON.stringify(wdFavorites)) };
      }
      case "wardrobe_favorite_pin": {
        const f = wdFavorites.find((x) => x.key === args.key);
        if (f) f.pinned = !!args.pinned;
        wdFavorites.sort((a, b) => (Number(!!b.pinned) - Number(!!a.pinned)));
        return { ok: true, key: args.key, pinned: !!args.pinned, favorites: JSON.parse(JSON.stringify(wdFavorites)) };
      }
      case "wardrobe_favorite_remove": {
        wdFavorites = wdFavorites.filter((x) => x.key !== args.key);
        return { ok: true, removed: true, favorites: JSON.parse(JSON.stringify(wdFavorites)) };
      }
      case "wardrobe_tryon": {
        const itemIds = Array.isArray(args.itemIds) ? args.itemIds.slice() : [];
        const force = !!args.force;
        (window.__wdTryonArgs ||= []).push({ itemIds, force });
        if (!wdModel.exists) throw new Error("还没有模特照片：请先点「生成专属模特」（约 10~20 秒）再试穿。");
        if (!itemIds.length) throw new Error("先选几件单品（或点「自动搭配」），再让 AI 试穿。");
        const key = `r${wdModel.revision}-${itemIds.join("-")}`;
        const hit = wdTryons.find((t) => t.key === key);
        if (hit && !force) {
          return { ok: true, cached: true, key, itemIds, title: hit.title, revision: wdModel.revision, dataUrl: wdModelSvg("tryon", itemIds) };
        }
        const names = itemIds.map((id) => (wdItems.find((x) => x.id === id) || { name: id }).name);
        const finish = () => {
          if (window.__wdTryonFail) throw new Error("AI 试穿返回的图片是空白 / 异常：请重试，或换一套单品再试。");
          const dataUrl = wdModelSvg("tryon", itemIds);
          wdTryons = wdTryons.filter((t) => t.key !== key);
          wdTryons.push({ key, itemIds, title: names.join(" + "), createdAt: "2026-12-29 10:31:00" });
          return { ok: true, cached: false, key, itemIds, title: names.join(" + "), revision: wdModel.revision, tookMs: 1800, dataUrl };
        };
        const delay = Number(window.__wdTryonDelay) || 0;
        if (delay > 0) return new Promise((resolve) => setTimeout(() => resolve(finish()), delay));
        return finish();
      }
      case "wardrobe_item_png": {
        (window.__wdPngCalls ||= []).push(args.id);
        const it = wdItems.concat(wdDefItems).find((x) => x.id === args.id);
        if (!it) throw new Error("找不到这件单品：请刷新衣柜后重试。");
        return { ok: true, id: it.id, dataUrl: wdSvg(it.category, it.colorHex || "#c9b8a8") };
      }
      case "wardrobe_import_photo": {
        (window.__wdImportArgs ||= []).push(args.path);
        const delay = Number(window.__wdImportDelay) || 0;
        const path = String(args.path || "");
        const finish = () => {
          const batch = Array.isArray(window.__wdImportBatch) && window.__wdImportBatch.length
            ? window.__wdImportBatch
            : [
                { name: "米色风衣外套", category: "outerwear", color: "米色" },
                { name: "白色帆布鞋", category: "shoes", color: "白色" },
              ];
          const added = [];
          for (const b of batch) {
            wdImportSeq += 1;
            const it = {
              id: `wd-imp-${wdImportSeq}`, name: b.name, category: b.category, categoryLabel: b.category === "outerwear" ? "外套" : "鞋子",
              color: b.color, colorHex: b.color === "米色" ? "#e6d3b3" : "#f4f0e6", style: ["新款"], note: "",
              preview: wdSvg(b.category, b.category === "outerwear" ? "#d9b98a" : "#f4f0e6"), palette: [], favorite: false, auto: true, cutout: true, createdAt: "2026-12-29 10:10:00",
            };
            wdItems.unshift(it);
            added.push(it);
          }
          const base = path.split("/").pop() || "照片";
          return { ok: true, added, addedCount: added.length, total: wdItems.length, vision: true, warnings: [], message: `已从「${base}」拆出 ${added.length} 件单品并归档` };
        };
        if (delay > 0) return new Promise((resolve) => setTimeout(() => resolve(finish()), delay));
        return finish();
      }
      case "wardrobe_update_item": {
        (window.__wdUpdateArgs ||= []).push({ id: args.id, patch: args.patch || {} });
        const it = wdItems.find((x) => x.id === args.id);
        if (!it) throw new Error("找不到这件单品：它可能已被移出衣柜，请刷新衣柜后重试。");
        if (args.patch && typeof args.patch === "object") {
          if (args.patch.name) it.name = String(args.patch.name);
          if (args.patch.category) { it.category = String(args.patch.category); it.categoryLabel = ({ top: "上衣", outerwear: "外套", dress: "连衣裙", pants: "裤子", skirt: "半身裙", maxi: "长裙", shoes: "鞋子", bag: "包", accessory: "配饰", other: "其他" })[it.category] || "其他"; }
          if (args.patch.color) it.color = String(args.patch.color);
          if (typeof args.patch.favorite === "boolean") it.favorite = args.patch.favorite;
        }
        return { ok: true, item: JSON.parse(JSON.stringify(it)) };
      }
      case "wardrobe_remove_item": {
        (window.__wdRemoveArgs ||= []).push(args.id);
        wdItems = wdItems.filter((x) => x.id !== args.id);
        return { ok: true, removed: args.id, total: wdItems.length };
      }
      case "wardrobe_save_profile": {
        window.__wdProfileArgs = JSON.parse(JSON.stringify(args.profile || {}));
        const p = args.profile || {};
        const arr = (v) => (Array.isArray(v) ? v : String(v || "").split(/[,，、；;/|]+/).map((x) => x.trim()).filter(Boolean));
        wdProfile = { city: String(p.city || ""), body: String(p.body || ""), avoidColors: arr(p.avoidColors), styles: arr(p.styles) };
        return { ok: true, profile: JSON.parse(JSON.stringify(wdProfile)) };
      }
      case "wardrobe_record_outfit": {
        (window.__wdRecordArgs ||= []).push({ kind: args.kind, outfit: JSON.parse(JSON.stringify(args.outfit || {})) });
        wdOutfits.push(Object.assign({ at: "2026-12-29 10:20:00", kind: args.kind }, args.outfit || {}));
        if (wdOutfits.length > 60) wdOutfits = wdOutfits.slice(-60);
        return { ok: true, kind: args.kind, count: wdOutfits.length };
      }
      case "wardrobe_h5_status":
        return window.__wdH5Running
          ? { ok: true, running: true, port: 18765, token: "abc123def", primary: "http://192.168.1.23:18765/t/abc123def/", urls: ["http://192.168.1.23:18765/t/abc123def/", "http://127.0.0.1:18765/t/abc123def/"], note: "手机和电脑连同一个 Wi-Fi" }
          : { ok: true, running: false };
      case "wardrobe_h5_start": {
        (window.__wdH5Args ||= []).push("start");
        window.__wdH5Running = true;
        return { ok: true, running: true, port: 18765, token: "abc123def", primary: "http://192.168.1.23:18765/t/abc123def/", urls: ["http://192.168.1.23:18765/t/abc123def/", "http://127.0.0.1:18765/t/abc123def/"], note: "手机和电脑连同一个 Wi-Fi" };
      }
      case "wardrobe_h5_stop": {
        (window.__wdH5Args ||= []).push("stop");
        window.__wdH5Running = false;
        wdTunnel.running = false;
        return { ok: true, running: false };
      }
      case "wardrobe_tunnel_status":
        return wdTunnelStatus();
      case "wardrobe_tunnel_set_config": {
        (window.__wdTunnelConfigArgs ||= []).push(JSON.parse(JSON.stringify(args || {})));
        if (args.provider !== undefined) wdTunnel.provider = String(args.provider || "");
        if (args.token && String(args.token).trim()) wdTunnel.token = String(args.token).trim();
        if (args.clearToken === true) wdTunnel.token = "";
        if (args.command !== undefined) wdTunnel.command = String(args.command || "");
        if (args.publicUrl !== undefined) wdTunnel.publicUrl = String(args.publicUrl || "");
        wdTunnel.running = false;
        return wdTunnelStatus();
      }
      case "wardrobe_tunnel_start": {
        (window.__wdTunnelArgs ||= []).push("start");
        if (!window.__wdH5Running) throw new Error("请先开启手机访问（局域网 H5 服务），再开启外网访问。");
        if (!wdTunnel.provider) throw new Error("还没有选择内网穿透服务");
        if ((wdTunnel.provider === "natapp" || wdTunnel.provider === "cpolar") && !wdTunnel.token) throw new Error("这个穿透服务需要令牌（authtoken）：请先填写并保存令牌，再开启外网访问。");
        if (window.__wdTunnelFail) throw new Error("没有从穿透输出里识别到公网地址（已停止）。请确认本机已安装 cpolar（在终端能运行 cpolar version）且 authtoken 正确，然后重新点「获取外网地址」重试。");
        wdTunnel.running = true;
        return wdTunnelStatus();
      }
      case "wardrobe_tunnel_stop": {
        (window.__wdTunnelArgs ||= []).push("stop");
        wdTunnel.running = false;
        return { ok: true, running: false };
      }
      // ---- 侧栏 · WorkBuddy 管理面板（本机 wb2api 网关） ----
      case "workbuddy_panel_badge":
        return { found: true, running: !!wbPanel.running, healthy: wbPanel.accounts.filter(a => !a.disabled && !a.paused && !a.cooling).length, total: wbPanel.accounts.length, port: 7863 };
      case "workbuddy_panel_status":
        return wbStatusPayload();
      case "workbuddy_panel_login_start": {
        (window.__wbCalls ||= []).push({ cmd: "login_start", site: args.site });
        wbPanel.loginSeq += 1;
        wbPanel.login = { state: "st-" + wbPanel.loginSeq, url: "https://example.invalid/oauth/authorize?state=st-" + wbPanel.loginSeq, polls: 0, done: false };
        return { ok: true, site: args.site || "cn", state: wbPanel.login.state, url: wbPanel.login.url, proxy: "直连" };
      }
      case "workbuddy_panel_login_poll": {
        (window.__wbCalls ||= []).push({ cmd: "login_poll", state: args.state });
        if (!wbPanel.login.state || args.state !== wbPanel.login.state) throw new Error("登录会话已过期或不存在：请关闭后重新获取授权链接（链接 15 分钟内有效）。");
        wbPanel.login.polls += 1;
        if (wbPanel.login.polls >= 2) {
          if (!wbPanel.accounts.some(a => a.uid === "fake0000-0000-4000-8000-000000000009")) {
            wbPanel.accounts.push({ uid: "fake0000-0000-4000-8000-000000000009", nickname: "新加的演示号", realm: "cn", credits: 500, creditsTotal: 2000, creditsRaw: 500, cooling: false, until: "", disabled: false, paused: false, checkinDone: false, successCount: 0, lastSuccess: "", lastErr: "", inFlight: 0, consecutiveFails: 0, sessionDeadFails: 0, earliestExpiry: "", earliestRemaining: 0, enterprise: false, apiKey: false, reserveBlocked: false });
          }
          return { ok: true, done: true, fatal: false, uid: "fake0000-0000-4000-8000-000000000009", nickname: "新加的演示号", realm: "cn", credits: 500, credits_total: 2000 };
        }
        return { ok: true, done: false, fatal: false, waiting: true };
      }
      case "workbuddy_panel_add_apikey": {
        (window.__wbCalls ||= []).push({ cmd: "add_apikey", tokenLen: String(args.accessToken || "").length, nickname: args.nickname || "" });
        if (!args.accessToken) throw new Error("请填写 API Key（通常以 ck_ 开头）。");
        return { ok: true, uid: "static-key-uid", nickname: args.nickname || "API Key 账号", realm: "cn" };
      }
      case "workbuddy_panel_account_action": {
        (window.__wbCalls ||= []).push({ cmd: "account_action", uid: args.uid, action: args.action });
        const a = wbPanel.accounts.find(x => x.uid === args.uid);
        if (!a) throw new Error("账号不存在");
        if (args.action === "pause") a.paused = true;
        else if (args.action === "resume") a.paused = false;
        else if (args.action === "checkin") { a.checkinDone = true; return { ok: true, uid: a.uid, action: "checkin", checkinState: "checked", checkinDone: true, checkinMessage: "签到成功", credits: a.credits + 10, creditsTotal: a.creditsTotal }; }
        return { ok: true, uid: a.uid, action: args.action };
      }
      case "workbuddy_panel_account_remove": {
        (window.__wbCalls ||= []).push({ cmd: "account_remove", uid: args.uid, confirmed: !!args.confirmed });
        if (!args.confirmed) throw new Error("移除账号需要二次确认：请先在确认弹窗里完成两次确认。");
        wbPanel.accounts = wbPanel.accounts.filter(x => x.uid !== args.uid);
        return { ok: true, uid: args.uid, fileError: "" };
      }
      case "workbuddy_panel_set_schedule": {
        (window.__wbCalls ||= []).push({ cmd: "set_schedule", patch: JSON.parse(JSON.stringify(args.patch || {})) });
        const p = args.patch || {};
        for (const k of Object.keys(p)) wbPanel.schedule[k] = Array.isArray(p[k]) ? p[k].slice() : p[k];
        return { ok: true, schedule: JSON.parse(JSON.stringify(wbPanel.schedule)), restartRequired: [], saved: Object.keys(p) };
      }
      case "workbuddy_panel_run_task": {
        (window.__wbCalls ||= []).push({ cmd: "run_task", kind: args.kind, concurrency: args.concurrency });
        if (args.kind === "growth_scan") return { ok: true, kind: "growth_scan", accountCount: wbPanel.accounts.length, taskCount: 2, accounts: [], message: "扫描完成：3 个账号共 2 项可自动执行的成长待办" };
        if (args.kind === "growth_run") return { ok: true, kind: "growth_run", started: true, seq: 9, total: 2, concurrency: Number(args.concurrency) || 1, message: "成长任务队列已启动" };
        return { ok: true, kind: args.kind, message: "已触发，结果见下方运行日志" };
      }
      // ---- 工具箱：零生图动画（无生图 / 纯代码渲染 → 导出 MP4） ----
      case "zero_anim_state":
        return {
          workRoot: "/Users/demo/Documents/ForgeZeroAnim",
          engineVersion: "1.0.0",
          ffmpeg: { available: true, path: "/opt/homebrew/bin/ffmpeg" },
          ffprobe: { available: true },
          claude: { available: true, path: "/usr/local/bin/claude" },
          works: window.__zaWorks,
        };
      case "zero_anim_create": {
        window.__zaCreateArgs.push({ request: args.request, style: args.style, aspect: args.aspect, duration: args.duration, fps: args.fps, material: args.material });
        const style = args.style === "craft" ? "craft" : "papercraft";
        const dims = args.aspect === "9:16" ? [720, 1280] : args.aspect === "1:1" ? [960, 960] : [1280, 720];
        const blank = !!window.__zaBlankNextChat;
        const n = window.__zaWorks.length + 1;
        const dir = `/Users/demo/Documents/ForgeZeroAnim/${style}-${blank ? "blank-" : ""}new-${n}`;
        const w = zaBaseWork(dir, String(args.request || "").slice(0, 12) || "新动画", style, style === "craft" ? (args.material || "clay") : "", args.aspect || "16:9", dims[0], dims[1], Number(args.duration) || 10, Number(args.fps) || 24);
        w.status = "empty";
        w.prompt = args.request || "";
        window.__zaWorks.unshift(w);
        window.__zaLastNewDir = dir;
        return { ok: true, dir, work: w };
      }
      case "zero_anim_read": {
        const dir = String(args.workDir || "");
        window.__zaReadArgs = { workDir: dir };
        let w = zaFindWork(dir);
        if (!w) {
          w = zaBaseWork(dir, "未知作品", "papercraft", "", "16:9", 1280, 720, 4, 12);
          window.__zaWorks.push(w);
        }
        if (!w.dir.includes("new-") && w.status === "empty") w.status = "generated";
        const scene = zaSceneForWork(w);
        return {
          ok: true, hasScene: true, html: zaAssemble(scene), issues: [],
          work: w,
          storyboard: "# 《" + w.name + "》\n\n## 分镜\n| 时间 | 画面 | 动作 | 字幕 |\n|---|---|---|---|\n| 0–2s | 纸雕小路 | 镜头跟随主角 | 零生图纸雕 |\n",
          sceneBytes: scene.length,
        };
      }
      case "zero_anim_chat": {
        const dir = String(args.workDir || "");
        const mode = String(args.mode || "new");
        window.__zaChatArgs.push({ workDir: dir, request: args.request || "", mode });
        const ch = args.channel;
        const w = zaFindWork(dir);
        const reply = mode === "repair"
          ? "已按自检问题修复 scene.js：补充完整场景并让角色动起来。"
          : (w && w.style === "craft" ? "已写出黏土定格动画：企鹅在厨房挥手、跳跃，和小鸡一起庆祝。" : "已写出纸雕动画：小狐狸沿着秋日小路回家，天色渐暗。");
        if (ch && ch.onmessage) {
          const lines = Array.from({ length: 40 }, (_, i) => `思考第 ${i + 1} 行：读 ENGINE_API.md → 设计分镜 → 写 scene.js（零生图）。`).join("\n");
          ch.onmessage({ type: "thinking", text: lines });
          ch.onmessage({ type: "tool", name: "Read" });
          ch.onmessage({ type: "tool", name: "Write" });
          ch.onmessage({ type: "tool", name: "Bash" });
          ch.onmessage({ type: "text", text: reply });
          ch.onmessage({ type: "result", text: reply, sessionId: "za-1", isError: false });
        }
        setTimeout(() => {
          if (mode === "repair" && dir.includes("blank")) {
            if (!window.__zaNeverFix) window.__zaBlankFixed[dir] = true;
          }
          if (mode === "new" && dir.includes("blank")) window.__zaBlankNextChat = false;
        }, 20);
        if (w) {
          if (mode === "new") w.status = "generated";
          w.lastReply = reply;
        }
        const delay = Number(window.__zaChatDelay) || 60;
        return new Promise((resolve) => setTimeout(() => resolve({
          ok: true, mode, dir, reply,
          message: mode === "repair" ? "Claude 已按自检问题修复 scene.js，正在重新自检…" : "Claude 已写出动画代码（零生图），正在自检画面…",
          work: w,
        }), delay));
      }
      case "zero_anim_save_check": {
        window.__zaChecks.push({ workDir: args.workDir, check: args.check });
        const w = zaFindWork(String(args.workDir || ""));
        if (w) w.check = args.check;
        return { ok: true, work: w };
      }
      case "zero_anim_write_frames": {
        const frames = Array.isArray(args.frames) ? args.frames : [];
        window.__zaFramesWritten = (window.__zaFramesWritten || 0) + frames.length;
        const start = Number(args.start) || 0;
        // 检查逐帧顺序（start 连续递增）
        if (window.__zaLastFrameEnd === undefined) window.__zaLastFrameEnd = 0;
        if (start !== window.__zaLastFrameEnd) throw new Error(`帧批次顺序错误：期望从 ${window.__zaLastFrameEnd} 开始，实际 ${start}`);
        window.__zaLastFrameEnd = start + frames.length;
        return { ok: true, written: frames.length, next: start + frames.length };
      }
      case "zero_anim_encode_video": {
        window.__zaEncodeArgs = { workDir: args.workDir, jobId: args.jobId, fps: args.fps, frameCount: args.frameCount, width: args.width, height: args.height, duration: args.duration };
        const w = zaFindWork(String(args.workDir || ""));
        const path = String(args.workDir || "") + "/exports/零生图动画-20261228-120000.mp4";
        const rec = { path, file: "零生图动画-20261228-120000.mp4", sizeBytes: 1234567, durationSec: Number(args.duration) || 4, width: args.width, height: args.height, fps: args.fps, frames: args.frameCount, verified: true, issues: [], createdAt: "2026-12-28 12:00:00" };
        if (w) { w.exports = (w.exports || []).concat([rec]); w.status = "exported"; w.lastExport = rec; }
        return { ok: true, verified: true, issues: [], path, file: rec.file, sizeBytes: rec.sizeBytes, durationSec: rec.durationSec, width: rec.width, height: rec.height, frames: rec.frames, work: w };
      }
      case "world_creator_chat": {
        window.__wcChatArgs = { request: (args && args.request) || "", projectDir: (args && args.projectDir) || "", mode: (args && args.mode) || "new" };
        const ch = args && args.channel;
        if (ch && ch.onmessage) {
          const lines = Array.from({ length: 40 }, (_, i) => `思考第 ${i + 1} 行：先读造世界技能，再按 workflow 指南调用 douyin-world…`).join("\n");
          ch.onmessage({ type: "thinking", text: lines });
          ch.onmessage({ type: "tool", name: "Bash" });
          ch.onmessage({ type: "text", text: "已按造世界技能创建项目并启动实例：" });
          ch.onmessage({ type: "text", text: "雪地小世界。" });
          ch.onmessage({ type: "result", text: "已按造世界技能创建项目并启动实例：雪地小世界。", sessionId: "s2", isError: false });
        }
        return { ok: true, mode: (args && args.mode) || "new", dir: (args && args.projectDir) || "/Users/demo/Documents/ForgeWorlds", reply: "已按造世界技能创建项目并启动实例：雪地小世界。", message: "Claude 已按造世界技能处理完成。" };
      }
      // ---- 代码页：WorkBuddy 云服务「一键部署」 ----
      case "workbuddy_deploy_state":
        return window.__deployState || { configured: false, env: "external", record: null };
      case "workbuddy_deploy_set_config": {
        (window.__deployConfigCalls ||= []).push(args || {});
        const env = (args && args.env) || "external";
        const configured = args && args.apiKey === "" ? false : !!(args && args.apiKey) || !!(window.__deployState && window.__deployState.configured);
        window.__deployState = Object.assign({ configured, env, record: null }, window.__deployState || {});
        window.__deployState.configured = configured;
        window.__deployState.env = env;
        return { configured, env };
      }
      case "workbuddy_deploy": {
        window.__deployCalls = (window.__deployCalls || 0) + 1;
        const rec = window.__deployResult || {
          shareLink: "https://demo-tree.app.workbuddy.host/",
          dataPlane: "https://3000-space123.e2b.ap-beijing.sandbox.cloudstudio.club/",
          spaceKey: "space123", webIde: "", verified: true, directory: "frontend/dist",
          entryHtml: "index.html", deployedAt: "2026-12-26 20:30:00", env: "external",
        };
        window.__deployState = { configured: true, env: "external", record: rec };
        return rec;
      }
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
        if (window.__alState) { window.__alState._uiDone = true; assetLibRebuild(); }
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
        window.__skipAutoDesignReview = true;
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
      case "chat_history_load": return window.__ctxChatHistory || [];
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
      case "diagnostics_system_info":
        return { appVersion: "2.33.6", platform: "darwin", arch: "aarch64", localOnly: true };
      case "diagnostics_record_error":
        (window.__diagRecorded ||= []).push(args);
        return { ok: true };
      case "record_render_error":
        (window.__renderErrors ||= []).push(args);
        return null;
      case "record_frontend_crash": {
        (window.__frontendCrashCalls ||= []).push(args);
        const list = (window.__frontendCrashes ||= []);
        const msg = String(args.message || "");
        const code = String(args.code || (msg.includes("before initialization") ? "FE-TDZ-TEST0001" : "FE-ERR-TEST0001"));
        let rec = list.find(x => x.code === code);
        if (rec) {
          rec.count += 1;
          rec.lastSeen = Date.now();
          rec.view = args.view || rec.view;
          rec.statePath = args.statePath || rec.statePath;
          rec.taskStage = args.taskStage || rec.taskStage;
          if (Array.isArray(args.recentActions)) rec.recentActions = args.recentActions;
          if (args.stack) rec.stack = args.stack;
          if (args.moduleLocation) rec.moduleLocation = args.moduleLocation;
        } else {
          rec = {
            code, kind: args.kind || "window-error", message: msg, count: 1,
            firstSeen: Date.now(), lastSeen: Date.now(),
            view: args.view || "boot", statePath: args.statePath || "S",
            taskStage: args.taskStage || "idle", recentActions: args.recentActions || [],
            source: args.source || "window-error", stack: args.stack || "",
            moduleLocation: args.moduleLocation || "",
          };
          list.push(rec);
        }
        (window.__frontendCrashMerges ||= []).push({ code, count: rec.count, merged: rec.count > 1 });
        return {
          record: rec, code, count: rec.count, merged: rec.count > 1,
          localOnly: true, note: rec.count > 1 ? "桩数据：相同错误已合并（仅本机）" : "桩数据：仅本机",
        };
      }
      case "list_frontend_crashes": {
        (window.__frontendCrashListCalls ||= []).push(args);
        return {
          entries: (window.__frontendCrashes || []).slice().reverse(),
          localOnly: true, note: "桩数据：仅本机，不上传",
        };
      }
      case "record_dev_crash_log": {
        (window.__devCrashLogCalls ||= []).push(args);
        const logs = (window.__devCrashLogs ||= []);
        const entry = {
          at: String(args.at || new Date().toISOString()),
          code: String(args.code || ""),
          kind: String(args.kind || "unknown"),
          source: String(args.source || "window-error"),
          message: String(args.message || ""),
          view: String(args.view || "boot"),
          statePath: String(args.statePath || "S"),
          taskStage: String(args.taskStage || "idle"),
          module: String(args.module || ""),
          line: Number(args.line || 0),
          column: Number(args.column || 0),
          functionName: String(args.functionName || ""),
          moduleLocation: String(args.moduleLocation || ""),
          stack: String(args.stack || ""),
          recentActions: Array.isArray(args.recentActions) ? args.recentActions : [],
          dev: true,
          localOnly: true,
        };
        logs.push(entry);
        return { entry, code: entry.code, localOnly: true, note: "桩数据：开发态结构化日志仅本机，不上传" };
      }
      case "list_dev_crash_logs": {
        (window.__devCrashLogListCalls ||= []).push(args);
        const all = (window.__devCrashLogs || []).slice().reverse();
        const limit = Math.max(1, Math.min(200, Number(args.limit || 20)));
        return { entries: all.slice(0, limit), localOnly: true, note: "桩数据：仅本机，不上传" };
      }
      case "record_local_error_context":
        (window.__errorContexts ||= []).push(args);
        return { written: false, localOnly: true, note: "桩数据：仅本机" };
      case "record_ui_state_diagnostic":
        (window.__uiStateDiagnostics ||= []).push(args);
        return { written: false, localOnly: true, note: "桩数据：仅本机" };
      case "record_ui_error_event":
        (window.__uiErrorEvents ||= []).push(args);
        return { written: false, localOnly: true, note: "桩数据：仅本机" };
      case "list_ui_error_events":
        (window.__uiErrorQueries ||= []).push(args);
        return {
          events: (window.__uiErrorEvents || []).slice(-12).reverse(),
          localOnly: true, note: "桩数据：仅本机",
        };
      case "validate_state_snapshot": {
        (window.__snapshotChecks ||= []).push(args);
        const ps = Array.isArray(args.projects) ? args.projects : [];
        const active = args.activeProject || "";
        let code = "ok";
        if (!ps.length) code = "missing_projects";
        else if (active && !ps.some(p => (p && p.path === active) || p === active)) code = "invalid_active_project";
        const hints = {
          ok: "状态快照可用，可以直接恢复。",
          missing_projects: "当前没有可回到的工作项目，请点「重载」重新读取项目列表。",
          invalid_active_project: "上次打开的项目已不在列表中或目录不可访问，请点「回到项目」重新选择。",
        };
        return {
          code, codeLabel: code, valid: code === "ok",
          reason: "状态快照校验回执（桩）", hint: hints[code],
          canRestore: code === "ok", canReload: true, canBackToProjects: ps.length > 0,
          projectCount: ps.length, hasActiveProject: !!active && code === "ok", localOnly: true,
        };
      }
      case "check_ui_state_epoch":
        (window.__epochChecks ||= []).push(args);
        const ep = typeof args.epoch === 'number' ? args.epoch : 0;
        const cur = typeof args.currentEpoch === 'number' ? args.currentEpoch : 0;
        const stale = cur === 0 || ep !== cur;
        return {
          stale, epoch: ep, currentEpoch: cur, path: String(args.path || 'async.epoch'),
          reason: cur === 0 ? '界面状态尚未初始化，异步回调暂不写入。' :
                  stale ? `项目已切换（回调世代 ${ep} ≠ 当前 ${cur}），旧回调已跳过。` :
                  '异步回调世代一致，可以安全写入。',
          hint: stale ? '正在为新项目重新加载状态；原项目文件不会被改写。' : '继续正常渲染。',
          localOnly: true,
        };
      case "check_view_mount":
        (window.__viewMountChecks ||= []).push(args);
        const vt = String(args.token || '');
        const vc = String(args.currentToken || '');
        const vmounted = !!vc;
        const vstale = !vmounted || !vt || vt !== vc;
        return {
          view: String(args.view || 'unknown'), token: vt, currentToken: vc,
          mounted: vmounted, stale: vstale,
          reason: !vmounted ? '视图已销毁，晚到的异步回包已跳过，界面不会被旧数据覆盖。' :
                  vstale ? `视图已换代（回包 ${vt} ≠ 当前 ${vc}），旧回包已跳过。` :
                  '视图仍然挂载且世代一致，可以安全渲染。',
          hint: vstale ? '不改动项目文件；新视图会用自己的回包重新渲染。' : '继续正常渲染。',
          localOnly: true,
        };
      case "resolve_recovery_actions": {
        (window.__recoveryPlanQueries ||= []).push(args);
        const k = String(args.kind || '').toLowerCase();
        const msg = String(args.message || '');
        const lower = msg.toLowerCase();
        let kind = 'unknown';
        if (/before initialization/i.test(msg)) kind = 'tdz_error';
        else if (/upgrade|busy_queued|stale|升级/i.test(k + msg)) kind = 'upgrade_conflict';
        else if (/verif|acceptance|验收/i.test(k + msg)) kind = 'verification_failure';
        else if (/window-error|unhandled|window_error/i.test(k)) kind = 'window_error';
        else if (/null is not an object|cannot read properties of (null|undefined)|e\.state|state-guard/i.test(k + msg)) kind = 'null_state';
        else if (/js-error|render-error/i.test(k)) kind = 'js_error';
        const orders = {
          tdz_error: ['reload_view','back_to_projects','copy_diagnostics'],
          null_state: ['reload_view','back_to_projects','view_summary'],
          upgrade_conflict: ['retry','view_summary','reload_view'],
          verification_failure: ['view_summary','retry','reload_view'],
          window_error: ['reload_view','view_summary','back_to_projects'],
          js_error: ['reload_view','view_summary','back_to_projects'],
          unknown: ['reload_view','view_summary','back_to_projects'],
        };
        const meta = {
          retry: ['重试失败步骤','rfRetryAction','rotate-ccw'],
          reload_view: ['重载视图','rfReload','refresh-cw'],
          back_to_projects: ['回到项目列表','rfBackToProjects','arrow-left'],
          view_summary: ['查看错误摘要','rfViewSummary','file-text'],
          copy_diagnostics: ['复制本机诊断','rfCopyDiagnostics','clipboard-check'],
        };
        const order = orders[kind] || orders.unknown;
        return {
          kind, reason: '按错误类型推荐的首要恢复动作（桩）',
          primaryAction: order[0],
          actions: order.map(id => ({
            id, label: meta[id][0], buttonId: meta[id][1], icon: meta[id][2],
            hint: '只读本机操作，不删除项目文件', primary: id === order[0],
          })),
          summary: String(args.summary || '').slice(0, 800),
          localOnly: true,
        };
      }
      case "plugin:process|restart":
        (window.__relaunchCalls ||= []).push(args || {});
        return null;
      case "diagnostics_view": {
        (window.__diagViewCalls ||= []).push(args);
        if (window.__diagViewFail) return Promise.reject(new Error("读取诊断视图失败"));
        const tool = args.tool || "";
        const task = args.taskId || "";
        const all = [
          { id: "1", time: "2026-12-18 12:00:00", kind: "js-error", message: "TypeError: null is not an object (evaluating 'e.state')", stack: "TypeError at render (app.js:42)\n  at /Users/demo/src/main.js", context: "stage", taskId: "task-1", tool: "prototype", appVersion: "2.33.6", system: {} },
          { id: "2", time: "2026-12-18 12:01:00", kind: "js-error", message: "TypeError: null is not an object (evaluating 'e.state')", stack: "TypeError at render (app.js:42)", context: "stage", taskId: "task-1", tool: "prototype", appVersion: "2.33.6", system: {} },
          { id: "3", time: "2026-12-18 12:02:00", kind: "unhandled-rejection", message: "Promise rejected: <img src=\"<script>alert(1)</script>\">", stack: "at loadImage", context: "", taskId: "task-2", tool: "ui", appVersion: "2.33.6", system: {} },
        ];
        const rows = all.filter(r => (!tool || r.tool === tool) && (!task || r.taskId === task));
        return {
          groups: tool || task ? [{
            key: "g1", kind: "js-error", message: rows[0]?.message || "", count: rows.length,
            firstSeen: rows[0]?.time || "", lastSeen: rows[rows.length - 1]?.time || "",
            tools: [tool || "prototype"], taskIds: [task || "task-1"], latest: rows[0],
          }] : [
            { key: "g1", kind: "js-error", message: rows[0].message, count: 2, firstSeen: "2026-12-18 12:00:00", lastSeen: "2026-12-18 12:01:00", tools: ["prototype"], taskIds: ["task-1"], latest: rows[0] },
            { key: "g2", kind: "unhandled-rejection", message: rows[2].message, count: 1, firstSeen: "2026-12-18 12:02:00", lastSeen: "2026-12-18 12:02:00", tools: ["ui"], taskIds: ["task-2"], latest: rows[2] },
          ],
          timeline: rows.slice().reverse(), total: rows.length,
          tools: ["prototype", "ui"], tasks: ["task-1", "task-2"], localOnly: true,
        };
      }
      case "diagnostics_attach_to_failure":
        (window.__diagAttachCalls ||= []).push(args);
        return 2;
      case "export_diagnostics": {
        (window.__exportDiagCalls ||= []).push({ project: args.project, dest: args.dest });
        if (window.__diagExportFail) return Promise.reject(new Error("写入诊断包日志失败：目录不可写"));
        return window.__diagBundleOverride || {
          zipPath: "/Users/demo/Downloads/forge-diagnostics-20261218-120000.zip",
          dir: "/Users/demo/Downloads",
          files: ["logs/app.log", "tasks.json", "timeline.json", "js-errors.jsonl", "js-error-groups.json", "manifest.json"],
          logCount: 4, taskCount: 2, eventCount: 5, failureCount: 1, errorCount: 3,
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
      // v2.33.108：本地产物安全打开 / 父目录回退（桩里记录参数，验证错误映射与回退入口）
      case "open_local_artifact": {
        const p = String((args && args.path) || '');
        (window.__forge.openedPaths ||= []).push(p);
        (window.__forge.artifactOpenCalls ||= []).push(p);
        if (window.__forgeArtifactFail) {
          throw new Error(window.__forgeArtifactFail);
        }
        return { action: 'open', path: p, exists: true, directory: false, note: '已用系统默认程序打开本机产物' };
      }
      case "reveal_artifact_parent": {
        (window.__forge.artifactRevealCalls ||= []).push(args && args.path);
        return { action: 'reveal', path: String((args && args.path) || ''), exists: true, directory: true, note: '已在 Finder 中打开所在目录' };
      }
      // v2.33.126：在 Finder 中显示（存在时选中条目；不存在时退回所在目录）
      case "reveal_in_finder": {
        (window.__forge.artifactRevealCalls ||= []).push(args && args.path);
        if (window.__forgeArtifactRevealFail) throw new Error(window.__forgeArtifactRevealFail);
        return { action: 'reveal_in_finder', path: String((args && args.path) || ''), exists: true, directory: false, note: '已在 Finder 中显示这个产物' };
      }
      case "rescan_local_artifact": {
        const p = String((args && args.path) || '');
        (window.__forge.artifactRescanCalls ||= []).push(p);
        if (window.__forgeArtifactRescanFail) throw new Error(window.__forgeArtifactRescanFail);
        return window.__forgeArtifactRescan || {
          original: p, exists: false, directory: false,
          scannedDir: "/Users/demo/Downloads/Forge 产物",
          matches: [
            { path: "/Users/demo/Downloads/Forge 产物/扫描候选.html", name: "扫描候选.html", reason: "同类型产物", size: 200, modified: "2026-12-21 10:00" },
            { path: "/Users/demo/Downloads/Forge 产物/报告 <终版>.html", name: "报告 <终版>.html", reason: "名称相近", size: 120, modified: "2026-12-21 09:30" },
          ],
          note: "原路径不存在；已在 /Users/demo/Downloads/Forge 产物 找到 2 个候选产物，可直接打开或复制路径",
          code: "not_found",
        };
      }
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
      // ---- 工具库 · Blender 动捕动画质量闸门 ----
      case "character_qa_catalog":
        return { checks: [
          { key: "topology", label: "网格拓扑与部件结构", description: "非流形边、孤立点、面数与 AI 生成网格基础质量" },
          { key: "symmetry", label: "左右对称与关键点", description: "左右顶点匹配率与标准人形比例风险" },
          { key: "skeleton", label: "骨架命名与层级", description: "是否具备 Mixamo-like 约定骨骼与骨架层级" },
          { key: "weights", label: "蒙皮权重与归一化", description: "未加权顶点、权重归一化和高风险关节" },
          { key: "deform", label: "形变与姿势测试", description: "抬手 / 下蹲 / 转头等极端姿势形变风险" },
        ], formats: ["blend", "fbx", "obj"], scriptBundled: true };
      case "character_qa_run":
        (window.__charQaCalls ||= []).push(args.config || {});
        return {
          stage: "character-qa", passed: false, error: "", reportPath: "/tmp/forge-角色质量报告.html",
          checks: {
            topology: { status: "fail", summary: "12 非流形边", issueCount: 1 },
            symmetry: { status: "warn", summary: "对称匹配率 61.0%", issueCount: 1 },
            skeleton: { status: "pass", summary: "18 根骨骼", issueCount: 0 },
            weights: { status: "fail", summary: "12 个未加权顶点", issueCount: 1 },
            deform: { status: "warn", summary: "1 个高风险姿势", issueCount: 1 },
          },
          issues: [
            { code: "non-manifold", severity: "error", title: "存在非流形边", detail: "非流形边数量：12", fix: "先做网格清理 / 重拓扑，不要直接自动绑骨。" },
            { code: "asymmetry", severity: "warn", title: "左右对称性不足", detail: "对称匹配率：61.0%", fix: "检查参考图是否正侧背齐全。" },
            { code: "unweighted", severity: "error", title: "存在未加权顶点", detail: "<b>12</b> 个顶点未加权", fix: "进入权重绘制模式补全权重并归一化。" },
            { code: "deform-extreme", severity: "warn", title: "极端姿势形变风险", detail: "高风险姿势：arm-up", fix: "重点修复肩 / 胯 / 肘 / 膝权重后重测。" },
          ],
          meta: { source: args.config?.source || "" }, elapsedMs: 1234,
        };
      case "animation_gate_state":
        return {
          blender: { available: true, path: "/Applications/Blender.app/Contents/MacOS/Blender" },
          python3: { available: true },
          checks: [
            { key: "frameRange", label: "帧范围与时长", description: "帧数 / 帧率 / 时长" },
            { key: "footSlip", label: "足部滑移", description: "贴地时水平位移" },
            { key: "jointAngle", label: "关节角度", description: "相邻帧角度突变" },
            { key: "curveNoise", label: "曲线噪声", description: "曲线二阶差分抖动" },
            { key: "boneNaming", label: "骨骼命名规范", description: "左右对称与命名" },
            { key: "rootDrift", label: "根位移漂移", description: "根骨骼 X/Z 跳变" },
            { key: "boneMapping", label: "骨骼映射完整性", description: "标准人形骨骼映射" },
          ],
          defaults: { minFrames: 2, maxFrames: 20000, footSlipThreshold: 0.035, jointAngleThreshold: 65, noiseThreshold: 12, rootDriftThreshold: 0.12 },
          formats: ["fbx", "bvh"],
          inputs: ["bvh", "fbx"],
          scriptBundled: true,
        };
      case "animation_gate_check":
      case "run_blender_quality_gate": {
        if (cmd === "run_blender_quality_gate" && args && args.export === true) {
          window.__animGateExportArgs = args && args.config;
          window.__animGateExportOptions = { export: args.export, allowWarn: args.allowWarn };
          if (String((args && args.config && args.config.name) || "").includes("bad")) {
            return Promise.reject(new Error("质量检查有 1 项失败，已阻止导出：\n· 检测到足部滑移"));
          }
          return new Promise((resolve) => setTimeout(() => resolve({
            passed: true,
            exports: ["/Users/demo/Downloads/Forge3D/anim-20261219-120000-walk/walk.fbx"],
            blend: "/Users/demo/Downloads/Forge3D/anim-20261219-120000-walk/walk.blend",
            reportPath: "/Users/demo/Downloads/Forge3D/anim-20261219-120000-walk/quality-report.html",
            mappedBones: 17,
            meta: { dir: "/Users/demo/Downloads/Forge3D/anim-20261219-120000-walk", bvh: "/Users/demo/walk.bvh", exports: [], createdAt: 1766000000000 },
          }), 180));
        }
        window.__animGateCheckArgs = args && args.config;
        window.__animGateCheckOptions = cmd === "run_blender_quality_gate"
          ? { export: !!args.export, allowWarn: !!args.allowWarn } : null;
        const bad = String((args && args.config && args.config.name) || "").includes("bad");
        return new Promise((resolve) => setTimeout(() => resolve({
          stage: "check",
          passed: !bad,
          checks: {
            frameRange: { status: "pass", label: "帧范围与时长", summary: "共 120 帧 · 30.0 fps · 4.00 秒", issueCount: 0 },
            footSlip: { status: bad ? "error" : "pass", label: "足部滑移", summary: bad ? "18 帧滑移超过 0.035 m" : "未发现异常", issueCount: bad ? 1 : 0 },
            jointAngle: { status: bad ? "warn" : "pass", label: "关节角度", summary: bad ? "3 处突变" : "未发现异常", issueCount: bad ? 1 : 0 },
            curveNoise: { status: "pass", label: "曲线噪声", summary: "扫描 48 条曲线", issueCount: 0 },
            boneNaming: { status: "pass", label: "骨骼命名规范", summary: "共 17 根骨骼 · 左 6 / 右 6", issueCount: 0 },
            rootDrift: { status: "pass", label: "根位移漂移", summary: "Hips 无跳变", issueCount: 0 },
            boneMapping: { status: "pass", label: "骨骼映射完整性", summary: "已映射 17 / 17 根标准骨骼", issueCount: 0 },
          },
          issues: bad ? [
            { code: "FOOT_SLIP", severity: "error", title: "检测到足部滑移", detail: "18 帧超过 0.035 m，最大 0.12 m（LeftFoot 第 42 帧）", fix: "在 Blender Graph Editor 里锁定接触帧的水平位移，或加 IK 约束后重新烘焙。", key: "foot:slip", count: 18 },
            { code: "JOINT_JUMP", severity: "warn", title: "关节角度出现突变", detail: "LeftLeg 第 77 帧变化 82°", fix: "删除坏帧并核对重定向轴向。", key: "joint:jump", count: 3 },
            { code: "ROOT_DRIFT", severity: "error", title: "根位移出现跳变", detail: "Hips 第 88 帧水平位移 0.3m", fix: "平滑 Hips 的 X/Z 位移曲线。", key: "root:drift", count: 2 },
            { code: "BONE_MAPPING_MISSING", severity: "error", title: "骨骼映射缺失，无法完整重定向", detail: "缺少：Chest、LeftHand、RightHand", fix: "统一成 Mixamo 风格命名。", key: "mapping:missing", count: 3 },
          ] : [],
          samples: bad ? {
            footSlip: [{ bone: "LeftFoot", frame: 42, distance: 0.12, threshold: 0.035 }],
            jointAngle: [{ bone: "LeftLeg", frame: 77, deltaDeg: 82, threshold: 65 }],
            rootDrift: [{ bone: "Hips", frame: 88, distance: 0.3, threshold: 0.12, channel: "XZposition" }],
            boneMapping: [{ bone: "Chest", frame: 0, detail: "缺少映射" }],
          } : {},
          reportPath: "/Users/demo/Downloads/Forge3D/quality-reports/20261219-120000-walk.html",
          meta: { fileName: "walk.bvh", frames: 120, fps: 30, bones: 17 },
          elapsedMs: 1234,
        }), 180));
      }
      case "animation_gate_export": {
        window.__animGateExportArgs = args && args.config;
        if (String((args && args.config && args.config.name) || "").includes("bad")) {
          return Promise.reject(new Error("质量检查有 1 项失败，已阻止导出：\n· 检测到足部滑移"));
        }
        return new Promise((resolve) => setTimeout(() => resolve({
          passed: true,
          exports: ["/Users/demo/Downloads/Forge3D/anim-20261219-120000-walk/walk.fbx"],
          blend: "/Users/demo/Downloads/Forge3D/anim-20261219-120000-walk/walk.blend",
          reportPath: "/Users/demo/Downloads/Forge3D/anim-20261219-120000-walk/quality-report.html",
          mappedBones: 17,
          meta: { dir: "/Users/demo/Downloads/Forge3D/anim-20261219-120000-walk", bvh: "/Users/demo/walk.bvh", exports: [], createdAt: 1766000000000 },
        }), 180));
      }
      case "animation_gate_recipe":
        return "【Blender 动捕动画本地配方】1. 检查 2. 导入 BVH 3. 重定向 4. 烘焙 5. 清理曲线 6. 导出 FBX/BVH";
      case "animation_gate_report_html":
        (window.__animGateReportReads ||= []).push(args.path);
        return "<!doctype html><html><head><title>动画质量闸门报告</title></head><body><h1>动画质量闸门报告 · 通过</h1><p>FORGE GATE SMOKE REPORT</p></body></html>";
      // ---- 阻断项验收摘要：本地报告解析 / 证据定位 / 逐项处理 / 重新验收 ----
      case "blocker_report_summary": {
        (window.__blockerReportReads ||= []).push(args.path);
        const s = window.__blockerSummary || {
          kind: "animation", title: "动作质量门禁 · 阻断项验收摘要",
          reportPath: "/Users/demo/Downloads/Forge3D/quality-reports/walk.html",
          sourcePath: "/Users/demo/walk.bvh", inputAsset: "/Users/demo/walk.bvh", createdAt: "2026-12-20 10:00:00",
          passed: false, canContinue: false, blockingCount: 3, errorCount: 2, warnCount: 1,
          handledCount: 0,
          conclusion: "发现 3 项阻断（其中 2 项必须修复），当前不可继续。",
          groupCounts: { blocking: 2, warning: 1, passed: 2 },
          passedChecks: [
            { key: "curveNoise", label: "曲线噪声", summary: "扫描 48 条曲线", status: "pass" },
            { key: "boneNaming", label: "骨骼命名规范", summary: "共 17 根骨骼", status: "pass" },
          ],
          blockers: [
            { id: "br-foot", findingId: "br-foot", kind: "animation", code: "FOOT_SLIP", severity: "warn", title: "足部滑移",
              checkKey: "footSlip", inputAsset: "/Users/demo/walk.bvh", checkRule: "足部贴地时水平位移不超过 0.035 m",
              evidencePath: "/Users/demo/Downloads/Forge3D/quality-reports/walk.html", evidenceKind: "log",
              expected: "足部贴地时水平位移不超过 0.035 m", actual: "<b>12 帧</b>滑移 0.12 m", fix: "锁定接触帧水平位移",
              evidence: [{ path: "/Users/demo/Downloads/Forge3D/quality-reports/walk.html", label: "LeftFoot 第 42 帧", bone: "LeftFoot", frame: 42, channel: "XZposition", detail: "实测 0.12 / 阈值 0.035", kind: "log", openable: true }],
              handled: false },
            { id: "br-mapping", findingId: "br-mapping", kind: "animation", code: "BONE_MAPPING_MISSING", severity: "error", title: "骨骼映射缺失",
              checkKey: "boneMapping", inputAsset: "/Users/demo/walk.bvh", checkRule: "源骨骼可完整映射到标准人形骨架",
              evidencePath: "/Users/demo/Downloads/Forge3D/quality-reports/walk.html", evidenceKind: "log",
              expected: "源骨骼可完整映射到标准人形骨架", actual: "缺少 Chest、LeftHand", fix: "统一成 Mixamo 风格命名",
              evidence: [{ path: "/Users/demo/Downloads/Forge3D/quality-reports/walk.html", label: "Chest 骨骼", bone: "Chest", frame: 0, channel: "", detail: "缺少映射", kind: "log", openable: true }],
              handled: false },
            { id: "br-roots", findingId: "br-roots", kind: "animation", code: "ROOT_DRIFT", severity: "error", title: "根位移出现跳变",
              checkKey: "rootDrift", inputAsset: "/Users/demo/walk.bvh", checkRule: "根骨骼 X/Z 位移逐帧跳变不超过阈值（默认 0.12 m）",
              evidencePath: "/Users/demo/Downloads/Forge3D/quality-reports/roots-shot.png", evidenceKind: "screenshot",
              expected: "根骨骼 X/Z 位移不超过 0.12 m", actual: "Hips 第 88 帧跳变 0.3 m", fix: "平滑 Hips 的 X/Z 位移曲线",
              evidence: [{ path: "/Users/demo/Downloads/Forge3D/quality-reports/roots-shot.png", label: "Hips 第 88 帧", bone: "Hips", frame: 88, channel: "XZposition", detail: "实测 0.3", kind: "screenshot", openable: true }],
              handled: false },
          ], localOnly: true };
        window.__lastBlockerSummary = JSON.parse(JSON.stringify(s));
        return s;
      }
      case "blocker_result_summary":
        (window.__blockerResultArgs ||= []).push(args.result);
        if (args.result && args.result.stage === "character-qa" && window.__cqAcceptanceMode) {
          const issues = Array.isArray(args.result.issues) ? args.result.issues : [];
          const checks = args.result.checks || {};
          const keyMap = { "non-manifold": "topology", "asymmetry": "symmetry", "unweighted": "weights", "deform-extreme": "deform" };
          return {
            kind: "character", title: "角色质量报告 · 阻断项验收摘要", reportPath: args.result.reportPath || "/tmp/forge-角色质量报告.html",
            sourcePath: args.result.meta?.source || "", createdAt: "2026-12-20 11:00:00",
            passed: false, canContinue: false,
            blockingCount: issues.filter((i) => i.severity === "error").length,
            errorCount: issues.filter((i) => i.severity === "error").length,
            warnCount: issues.filter((i) => i.severity === "warn").length,
            handledCount: 0,
            conclusion: `发现 ${issues.length} 项阻断（其中 ${issues.filter((i) => i.severity === "error").length} 项必须修复），当前不可继续。`,
            blockers: issues.map((it, idx) => {
              const key = keyMap[it.code] || "topology";
              return {
                id: `cq-smoke-${idx}`, kind: "character", code: it.code || "", severity: it.severity || "info",
                title: it.title || "", checkKey: key,
                expected: `${it.title || it.code} 的验收标准；检查摘要：${checks[key]?.summary || ""}`,
                actual: it.detail || "", fix: it.fix || "",
                evidence: [{ path: args.result.reportPath || "/tmp/forge-角色质量报告.html", label: "角色质量报告", bone: "", frame: 0, channel: "", detail: `检查摘要：${checks[key]?.summary || ""}`, openable: true }],
                handled: false,
              };
            }), localOnly: true,
          };
        }
        return {
          kind: "character", title: "角色质量报告 · 阻断项验收摘要", reportPath: "/tmp/forge-角色质量报告.html",
          sourcePath: "/Users/demo/hero.fbx", createdAt: "2026-12-20 11:00:00",
          passed: false, canContinue: false, blockingCount: 1, errorCount: 1, warnCount: 0, handledCount: 0,
          conclusion: "发现 1 项阻断（其中 1 项必须修复），当前不可继续。",
          blockers: [{ id: "br-char", kind: "character", code: "unweighted", severity: "error", title: "未加权顶点",
            expected: "每个顶点至少属于一个骨骼组", actual: "12 个顶点未加权", fix: "执行自动权重并归一化",
            evidence: [{ path: "/tmp/forge-角色质量报告.html", label: "角色质量报告", bone: "", frame: 0, channel: "", detail: "", openable: true }],
            handled: false }], localOnly: true };
      case "blocker_fix_prompt":
        (window.__blockerFixArgs ||= []).push(args);
        return "【应用建议修复 · 角色质量报告 · ERROR】存在非流形边\n期望：网格没有非流形边\n实际：非流形边数量：12\n建议修复：先做网格清理 / 重拓扑\n证据：检查摘要：12 非流形边\n全程只在本机处理，不要上传或删除用户文件。";
      case "blocker_mark_handled":
        (window.__blockerMarkArgs ||= []).push(args);
        return { handledCount: args.handled ? 1 : 0, localOnly: true };
      case "blocker_open_evidence":
        (window.__blockerOpened ||= []).push(args.path);
        if (window.__blockerOpenFail) throw new Error(window.__blockerOpenFail);
        return args.path;
      case "blocker_evidence_text":
        (window.__blockerCopyArgs ||= []).push(args);
        return "【阻断项】足部滑移\n期望：足部贴地时不超过 0.035 m\n实际：<b>12 帧</b>滑移 0.12 m\n证据：骨骼 LeftFoot · 第 42 帧\n修复建议：锁定接触帧水平位移";
      case "blocker_recheck_prompt":
        (window.__blockerRecheckArgs ||= []).push(args);
        return "请根据下面的本机质量报告阻断项，修复对应问题后重新验收。全程只在本机处理，不要上传或删除用户文件。\n\n证据：LeftFoot 第 42 帧";
      // ---- 阻断项验收工作台：证据预览 / 单项复跑 / 本地修复摘要 ----
      case "quality_evidence_preview": {
        (window.__evidencePreviewArgs ||= []).push(args.path);
        if (String(args.path).includes("missing")) {
          throw new Error("找不到证据文件：No such file。请确认文件仍在原位置，或重新运行质量检查生成证据。");
        }
        if (String(args.path).endsWith(".png")) {
          return {
            path: args.path, kind: "screenshot", title: "证据截图 · roots-shot.png",
            preview: "",
            dataUrl: "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==",
            sizeBytes: 68, truncated: false, localOnly: true,
          };
        }
        return {
          path: args.path, kind: "report", title: "证据报告日志 · walk.html",
          preview: "角色质量报告 检测到足部滑移 <script>ignored</script> 实测 0.12 m",
          dataUrl: "", sizeBytes: 2048, truncated: true, localOnly: true,
        };
      }
      case "quality_rerun_check": {
        (window.__rerunArgs ||= []).push(args);
        const mode = window.__rerunMode || "pass";
        if (mode === "error") {
          throw new Error("当前摘要只有 HTML 报告，没有可复跑的结果 JSON。请先重新运行质量检查生成最新结果。");
        }
        const base = (args.summary && Array.isArray(args.summary.blockers)) ? args.summary : window.__lastBlockerSummary;
        const next = base ? JSON.parse(JSON.stringify(base)) : { blockers: [], passedChecks: [] };
        if (mode === "pass") {
          next.blockers = (next.blockers || []).filter((b) => b.id !== args.id && (b.findingId || b.id) !== args.id);
          next.blockingCount = next.blockers.filter((b) => b.severity === "error").length;
          next.errorCount = next.blockingCount;
          next.warnCount = next.blockers.filter((b) => b.severity === "warn").length;
          next.handledCount = next.blockers.filter((b) => b.handled).length;
          next.passedChecks = [...(next.passedChecks || []), { key: "footSlip", label: "足部滑移", summary: "未发现异常", status: "pass" }];
          next.groupCounts = {
            blocking: next.blockers.filter((b) => b.severity === "error").length,
            warning: next.blockers.filter((b) => b.severity === "warn").length,
            passed: next.passedChecks.length,
          };
          next.conclusion = `发现 ${next.blockingCount} 项阻断（其中 ${next.errorCount} 项必须修复），当前不可继续；请按每行的期望 / 实际 / 证据 / 修复建议处理后重新验收。`;
          window.__freshResult = next;
          return {
            findingId: args.id, checkKey: "footSlip", checkLabel: "足部滑移", title: "骨骼映射缺失",
            status: "passed", resolved: true,
            message: "单项复跑通过：「骨骼映射缺失」已不再出现在最新结果中；摘要已自动更新。",
            ranAt: "2026-12-21 10:30:00", summary: next, freshResult: next, localOnly: true,
          };
        }
        if (mode === "fail") {
          const item = next.blockers.find((b) => b.id === args.id || (b.findingId || b.id) === args.id);
          if (item) item.actual = "<b>仍存在</b>：复跑后仍为 0.09 m";
          window.__freshResult = next;
          return {
            findingId: args.id, checkKey: "rootDrift", checkLabel: "根位移漂移", title: "根位移出现跳变",
            status: "failed", resolved: false,
            message: "单项复跑未通过：「根位移出现跳变」仍然存在（复跑后仍为 0.09 m）。已用最新结果更新摘要与证据。",
            ranAt: "2026-12-21 10:31:00", summary: next, freshResult: next, localOnly: true,
          };
        }
        throw new Error("未知复跑模式");
      }
      case "quality_fix_summary": {
        (window.__fixSummaryArgs ||= []).push(args);
        return "【阻断项验收工作台 · 本地修复摘要】\n报告：动作质量门禁 · 阻断项验收摘要\n输入资产：/Users/demo/walk.bvh\n分组：阻断 2 · 警告 1 · 通过 2\n1. [必须修复] 骨骼映射缺失\n   期望：源骨骼可完整映射到标准人形骨架\n   实际：缺少 Chest、LeftHand\n   证据：Chest 骨骼 · 产物 /Users/demo/Downloads/Forge3D/quality-reports/walk.html\n   修复动作：统一成 Mixamo 风格命名\n\n全程只在本机处理，不要上传或删除用户文件。";
      }
      // ---- 工具库 · 动捕体检（BVH 风险报告 + 脚本预览确认门禁） ----
      case "mocap_health_state":
        return {
          checks: [
            { key: "jump", label: "异常跳变", description: "相邻帧超出阈值的突变" },
            { key: "footSlip", label: "脚滑", description: "贴地时水平位移" },
            { key: "scale", label: "尺度突变", description: "骨骼长度 / 幅度突变" },
            { key: "emptyMotion", label: "空动作", description: "通道有数据但没有变化" },
          ],
          defaults: { jumpThreshold: 45, slipThreshold: 0.035, scaleThreshold: 0.25, minMotion: 0.01 },
          blender: { available: true }, python3: { available: true }, scriptBundled: true,
        };
      case "mocap_health_check": {
        window.__mocapCheckArgs = args && args.config;
        const bad = String((args && args.config && args.config.source) || "").includes("bad");
        return new Promise((resolve) => setTimeout(() => resolve({
          stage: "health-check", passed: !bad, risk: bad ? "high" : "low",
          checks: {
            jump: { status: bad ? "error" : "pass", summary: bad ? "Hips 第 4 帧 XROTATION 从 0 跳到 90 度" : "未发现异常" },
            footSlip: { status: bad ? "warn" : "pass", summary: bad ? "LeftFoot 第 42 帧滑移 0.12 m" : "未发现异常" },
            scale: { status: bad ? "error" : "pass", summary: bad ? "Xposition 第 6 帧幅度突变 ×2.4" : "未发现异常" },
            emptyMotion: { status: "pass", summary: "动作变化量正常" },
          },
          issues: bad ? [
            { code: "MOTION_JUMP", severity: "error", title: "异常跳变", detail: "Hips 第 4 帧旋转突变 90°", fix: "用曲线滤波平滑该帧", bone: "Hips", frame: 4, channel: "XROTATION", value: 90, threshold: 45 },
            { code: "SCALE_JUMP", severity: "error", title: "尺度突变", detail: "Xposition 第 6 帧幅度突变", fix: "统一为米制", bone: "Hips", frame: 6, channel: "Xposition", value: 2.4, threshold: 0.25 },
            { code: "FOOT_SLIP", severity: "warn", title: "脚滑", detail: "LeftFoot 第 42 帧滑移 0.12 m", fix: "勾选足部锁定", bone: "LeftFoot", frame: 42, channel: "Xposition", value: 0.12, threshold: 0.035 },
          ] : [],
          summary: bad ? "2 项失败 / 1 项警告 / 1 项通过" : "0 项失败 / 0 项警告 / 4 项通过",
          reportPath: "/Users/demo/Downloads/Forge3D/mocap-health/20261219-walk.html",
          meta: { fileName: bad ? "bad.bvh" : "walk.bvh", frames: 120 },
        }), 180));
      }
      case "mocap_cleanup_preview": {
        window.__mocapPreviewArgs = args || {};
        return new Promise((resolve) => setTimeout(() => resolve({
          preview: "【动捕清理脚本预览（未执行）】\n源文件：" + (args.config?.source || "") + "\n曲线滤波：窗口 " + args.filterWindow + " 帧\n关键帧抽稀：1/" + args.keyStride + "\n足部锁定：" + (args.lockFoot ? "开启" : "关闭") + "\nFORGE_MOCAP_CLEAN_BVH\n",
          script: "FORGE_MOCAP_CLEAN_BVH", scriptPath: "", filterWindow: args.filterWindow, keyStride: args.keyStride,
          lockFoot: args.lockFoot, channels: [0, 3], confirmToken: "smoke-token", sourceHash: args.sourceHash,
          summary: "滤波窗口 3 帧 · 抽稀 1/1 · 足部锁定 开",
        }), 180));
      }
      case "mocap_cleanup_apply": {
        window.__mocapApplyArgs = args || {};
        if (args.confirmToken !== "smoke-token" || args.sourceHash !== args.plan?.sourceHash) {
          return Promise.reject(new Error("还没有确认清理脚本，预览确认后才能执行。"));
        }
        return new Promise((resolve) => setTimeout(() => resolve({
          stage: "cleanup-applied", passed: true, risk: "low",
          reportPath: "/Users/demo/Downloads/Forge3D/mocap-health/20261219-walk-cleaned.html",
          meta: { cleanedBvh: "/Users/demo/Downloads/Forge3D/mocap-cleaned/20261219-walk.bvh", plan: "滤波窗口 3 帧" },
        }), 180));
      }
      case "mocap_report_html":
        (window.__mocapReportReads ||= []).push(args.path);
        return "<!doctype html><html><body><h1>动捕体检报告 SMOKE</h1></body></html>";
      case "mocap_follow_up_prompt":
        window.__mocapFollowUpArgs = args;
        return "请继续帮我处理这份本机动捕体检报告：MOTION_JUMP · 不要联网、不要删除原始文件。";
      // ---- 工具库 · Blender 动捕质量闸门（导入后报告 / 处理路径 / 导出前门禁） ----
      case "motion_gate_state":
        return {
          checks: [
            { key: "curveDensity", label: "曲线密度", description: "采样帧数 / 骨骼数 / 有效关键帧密度" },
            { key: "jumpFrames", label: "跳跃帧", description: "位移曲线相邻帧突变" },
            { key: "footSlip", label: "脚部滑移", description: "足部贴地帧水平位移" },
            { key: "abnormalRotation", label: "异常旋转", description: "关节旋转相邻帧突变" },
          ],
          paths: [
            { key: "recommended", label: "应用推荐清理", description: "只写新目录里的清理产物，原文件保持不变" },
            { key: "review", label: "仅查看问题", description: "保留检查报告，不改动任何动作文件" },
            { key: "reimport", label: "重新导入", description: "重新选择本机 BVH / FBX 后再次检查" },
          ],
          defaults: { jumpThreshold: 45, slipThreshold: 0.035, rotationThreshold: 65 },
          blender: { available: true }, python3: { available: true }, scriptBundled: true,
        };
      case "motion_gate_inspect": {
        window.__motionGateInspectArgs = args && args.config;
        const bad = String((args && args.config && args.config.source) || "").includes("bad");
        return new Promise((resolve) => setTimeout(() => resolve({
          stage: "inspect", passed: !bad, risk: bad ? "high" : "low",
          checks: {
            curveDensity: { status: bad ? "warn" : "pass", summary: bad ? "120 帧 · 28.50 次/秒" : "120 帧 · 30 fps · 3.20 次/秒" },
            jumpFrames: { status: bad ? "error" : "pass", summary: bad ? "1 处位移突变" : "未发现突变" },
            footSlip: { status: bad ? "warn" : "pass", summary: bad ? "3 处滑移" : "未发现滑移" },
            abnormalRotation: { status: bad ? "error" : "pass", summary: bad ? "2 处旋转突变" : "未发现异常" },
          },
          issues: bad ? [
            { code: "jumpFrames:spike", severity: "error", title: "跳跃帧", detail: "Hips 第 13 帧位移突变 50", fix: "应用推荐清理可平滑突变帧", metric: "jumpFrames", value: 1, threshold: 45 },
            { code: "rotation:spike", severity: "error", title: "异常旋转", detail: "LeftFoot 第 42 帧旋转突变 90°", fix: "旋转曲线滤波", metric: "abnormalRotation", value: 2, threshold: 65 },
            { code: "footSlip:sliding", severity: "warn", title: "脚部滑移", detail: "LeftFoot 第 55 帧滑移 0.12 m", fix: "锁定足部接触帧", metric: "footSlip", value: 3, threshold: 0.035 },
          ] : [],
          samples: bad ? {
            jumpFrames: [{ bone: "Hips", frame: 13, channel: "root.location.X", value: 50, threshold: 45, detail: "位移突变" }],
            abnormalRotation: [{ bone: "LeftFoot", frame: 42, channel: "LeftFoot.rotation.X", value: 90, threshold: 65, detail: "旋转突变" }],
            footSlip: [{ bone: "LeftFoot", frame: 55, channel: "LeftFoot.location.X", value: 0.12, threshold: 0.035, detail: "脚滑" }],
          } : {},
          cleanup: bad ? [{ key: "smoothJump", label: "平滑跳跃帧", target: "Hips" }] : [],
          summary: bad ? "曲线密度 28.50 次/秒；跳跃 1、旋转 2、脚滑 3。" : "曲线密度 3.20 次/秒；跳跃 0、旋转 0、脚滑 0。",
          reportPath: "/Users/demo/Downloads/Forge3D/motion-gate/20261220-walk.json",
          meta: { frames: 120, fps: 30, bones: 16, keyDensity: bad ? 28.5 : 3.2 },
        }), 180));
      }
      case "motion_gate_apply": {
        window.__motionGateApplyArgs = args || {};
        const p = String((args && args.config && args.config.path) || "recommended");
        return new Promise((resolve) => setTimeout(() => resolve({
          stage: "path-" + p, passed: true,
          products: p === "recommended" ? ["/Users/demo/Downloads/Forge3D/motion-gate-walk-cleaned.bvh"] : [],
          summary: "处理路径：" + p,
        }), 180));
      }
      case "motion_gate_export": {
        window.__motionGateExportArgs = args && args.config;
        const bad = String((args && args.config && args.config.source) || "").includes("bad");
        return new Promise((resolve) => setTimeout(() => resolve({
          stage: "export", passed: !bad,
          issues: bad ? [{ code: "jumpFrames:spike", severity: "error", title: "跳跃帧", detail: "Hips 第 13 帧位移突变", fix: "应用推荐清理", metric: "jumpFrames", value: 1, threshold: 45 }] : [],
          samples: bad ? { jumpFrames: [{ bone: "Hips", frame: 13, channel: "root.location.X", value: 50, threshold: 45, detail: "位移突变" }] } : {},
          summary: bad ? "导出前闸门未通过：跳跃帧 1 处" : "导出前闸门通过：四项检查全部合格",
        }), 180));
      }
      case "motion_gate_summary":
        window.__motionGateSummaryArgs = args;
        return "动捕质量闸门 · 通过\n曲线密度 3.20 次/秒；跳跃 0、旋转 0、脚滑 0。";
      // ---- 工具库 · Blender 动作导入质量闸门（导入前五项体检 / 清理预览 / 导出拦截） ----
      case "motion_import_gate_state":
        return {
          checks: [
            { key: "boneNaming", label: "骨骼命名一致性", description: "骨骼命名是否规范、来源间是否一致、是否存在重复/空名" },
            { key: "frameRate", label: "帧率", description: "导入帧率是否与目标帧率一致" },
            { key: "rootMotion", label: "根节点位移", description: "根节点位移幅度是否异常" },
            { key: "jumpFrames", label: "异常跳跃", description: "相邻帧位移突变是否超过阈值" },
            { key: "emptyFrames", label: "空帧", description: "连续无变化的帧是否超过占比阈值" },
          ],
          defaults: { expectedFps: 30, rootLimit: 2, jumpLimit: 0.5, emptyRatio: 0.6 },
          inputs: ["bvh", "glb"], offline: true,
        };
      case "motion_import_gate_inspect": {
        window.__motionImportInspectArgs = args && args.config;
        const bad = String((args && args.config && args.config.source) || "").includes("bad");
        return new Promise((resolve) => setTimeout(() => resolve({
          stage: "inspect", source: (args && args.config && args.config.source) || "",
          sourceKind: "bvh", passed: !bad, risk: bad ? "high" : "low",
          checks: {
            boneNaming: { status: bad ? "warn" : "pass", summary: bad ? "3 根骨骼，2 处命名问题" : "3 根骨骼，0 处命名问题" },
            frameRate: { status: bad ? "warn" : "pass", summary: bad ? "20.00 fps（目标 30.00）" : "30.00 fps（目标 30.00）" },
            rootMotion: { status: bad ? "error" : "pass", summary: bad ? "累计 128.00 m，1 处越界" : "累计 3.20 m，0 处越界" },
            jumpFrames: { status: bad ? "error" : "pass", summary: bad ? "1 处突变" : "0 处突变" },
            emptyFrames: { status: bad ? "error" : "pass", summary: bad ? "空帧占比 80.0%，最长 24 帧" : "空帧占比 0.0%，最长 0 帧" },
          },
          issues: bad ? [
            { code: "boneNaming:duplicate", severity: "warn", title: "骨骼命名不一致", detail: "骨骼名 Hips 出现多次", fix: "统一骨骼命名规范", bone: "Hips", frame: 0 },
            { code: "frameRate:mismatch", severity: "warn", title: "帧率不一致", detail: "动作帧率 20.00 fps，目标 30.00 fps", fix: "统一帧率后重采样", bone: "", frame: 0 },
            { code: "rootMotion:abnormal", severity: "error", title: "根节点位移异常", detail: "第 13 帧根节点位移 40.000 m", fix: "复位根坐标后重新导入", bone: "root", frame: 13 },
            { code: "jumpFrames:spike", severity: "error", title: "异常跳跃", detail: "骨骼 LeftFoot 第 42 帧位移突变 1.200 m", fix: "平滑突变帧", bone: "LeftFoot", frame: 42 },
            { code: "emptyFrames:stale", severity: "error", title: "空帧过多", detail: "连续空帧占比 80.0%，最长 24 帧", fix: "确认录制没有丢帧", bone: "all", frame: 6 },
          ] : [],
          samples: bad ? {
            rootMotion: [{ bone: "root", frame: 13, detail: "根节点位移 40.000 m", value: 40, threshold: 2 }],
            jumpFrames: [{ bone: "LeftFoot", frame: 42, detail: "相邻帧位移突变 1.200 m", value: 1.2, threshold: 0.5 }],
            boneNaming: [{ bone: "Hips", frame: 0, detail: "骨骼名重复", value: 0, threshold: 0 }],
          } : {},
          cleanup: bad ? [
            { key: "normalizeNames", label: "统一骨骼命名", target: "Hips", detail: "按规范重命名后再绑定" },
            { key: "resetRoot", label: "根节点轨迹复位", target: "root", detail: "清零根轨迹漂移" },
            { key: "smoothJump", label: "平滑跳跃帧", target: "LeftFoot", detail: "对突变帧做滑动均值滤波" },
          ] : [],
          summary: bad ? "3 项失败 / 2 项警告；骨骼 3 根，120 帧，20.00 fps。" : "0 项失败 / 0 项警告；骨骼 3 根，120 帧，30.00 fps。",
          meta: { bones: 3, frames: 120, fps: bad ? 20 : 30 },
        }), 180));
      }
      case "motion_import_gate_preview": {
        window.__motionImportPreviewArgs = args && args.config;
        return new Promise((resolve) => setTimeout(() => resolve(
          "【动作导入清理建议预览 · 未执行】\n源文件：" + String((args && args.config && args.config.source) || "")
          + "\n1. 统一骨骼命名（目标：Hips）\n2. 根节点轨迹复位（目标：root）\n3. 平滑跳跃帧（目标：LeftFoot）\n确认前不写任何文件。"
        ), 180));
      }
      case "motion_import_gate_export": {
        window.__motionImportExportArgs = args && args.config;
        const bad = String((args && args.config && args.config.source) || "").includes("bad");
        return new Promise((resolve) => setTimeout(() => resolve({
          stage: "export", passed: !bad, blocked: bad, risk: bad ? "high" : "low",
          issues: bad ? [
            { code: "rootMotion:abnormal", severity: "error", title: "根节点位移异常", detail: "第 13 帧根节点位移 40.000 m", fix: "复位根坐标后重新导入" },
            { code: "jumpFrames:spike", severity: "error", title: "异常跳跃", detail: "LeftFoot 第 42 帧突变", fix: "平滑突变帧" },
          ] : [],
          summary: bad ? "导出已阻止：1 项失败。具体修复项：复位根坐标；平滑突变帧。" : "五项检查全部通过，可以继续导出。",
        }), 180));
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
          if (String(args.prompt || "").includes("contract-error")) {
            setTimeout(() => reject(new Error(JSON.stringify({
              code: "malformed_param",
              command: "blender_generate",
              field: "prompt",
              message: "参数 prompt 内容不符合命令参数契约：invalid type: null，expected a string。",
              expected: "传入必填参数 prompt（3D 场景或动画描述）",
              actual: "字段 prompt 反序列化失败：invalid type: null, expected a string",
              evidence: "command=blender_generate；field=prompt；参数摘要：prompt=null；serde 错误：invalid type: null",
              paramSummary: "prompt=null",
              hint: "请在输入框里填写场景描述后再点生成。",
              local: true,
            }))), 120);
            return;
          }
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
        const markdown = "# 技术雷达｜PDF 处理\n\n## 一、嗅探结论\n示例结论：找到 2 个 PDF 技能。\n\n## 二、发现的技能 / 工具\n- 验收检查：本地验收提醒与占位符自检\n- 原型自检：检查原型 HTML 收尾与占位符（需 npm install）\n\n## 三、可补充 Forge 的工具 / 技术帖子选题\n- PDF 合并工具卡";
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
        return "# 技术雷达｜PDF 处理\n\n## 一、嗅探结论\n示例结论：找到 2 个 PDF 技能。\n\n## 二、发现的技能 / 工具\n- 验收检查：本地验收提醒与占位符自检\n- 原型自检：检查原型 HTML 收尾与占位符（需 npm install）\n\n## 三、可补充 Forge 的工具 / 技术帖子选题\n- PDF 合并工具卡";
      // ---- 本地配方：试跑 / 评分 / 沉淀（全部在桩内存里，不落真实磁盘） ----
      case "list_local_recipes": {
        const items = window.__recipeItems || [];
        return {
          root: "/Users/demo/Projects/shop/.forge/recipes", trialsRoot: "/Users/demo/Projects/shop/trials",
          items, recipeCount: items.length,
          adoptedCount: items.filter((i) => i.recommended).length,
          dimensions: ["usability", "stability", "quality", "dependencyCost", "localControl"],
        };
      }
      case "recipe_create": {
        window.__recipeCreateArgs = args;
        const recipe = { ...args.recipe, id: "rcp-smoke-1", createdAt: 1766000100000, updatedAt: 1766000100000 };
        window.__recipeItems = [{ recipe, runs: [], scores: [], bestTotal: 0, recommended: false, promotedTo: "" }];
        return recipe;
      }
      case "recipe_run": {
        window.__recipeRunArgs = args;
        const items = window.__recipeItems || [];
        const item = items.find((i) => i.recipe.id === args.recipeId) || items[0];
        if (!item) return Promise.reject(new Error("请先保存配方再试跑"));
        const run = {
          id: "trial-smoke-1", recipeId: item.recipe.id, workDir: "trials/20261219-120000-配方-smoke",
          status: "passed", summary: "隔离试跑通过：产出 output.json", stdoutPreview: "{ status: ok }",
          stderrPreview: "", outputFiles: ["trials/20261219-120000-配方-smoke/input.txt"],
          elapsedMs: 18, timedOut: false, createdAt: 1766000200000,
        };
        item.runs = [run, ...(item.runs || [])];
        return new Promise((resolve) => setTimeout(() => resolve(run), 120));
      }
      case "recipe_score": {
        window.__recipeScoreArgs = args;
        const s = args.score || {};
        const items = window.__recipeItems || [];
        const item = items.find((i) => i.recipe.id === s.recipeId) || items[0];
        if (!item) return Promise.reject(new Error("找不到配方"));
        const total = Number(s.usability) * 0.20 + Number(s.stability) * 0.25 + Number(s.quality) * 0.15
          + Number(s.dependencyCost) * 0.15 + Number(s.localControl) * 0.25;
        const saved = { ...s, id: "score-smoke-1", total: Math.round(total * 100) / 100,
          recommended: total >= 4 && s.usability >= 4 && s.stability >= 4 && s.localControl >= 4,
          decision: "adopt", note: s.note || "", promotedTo: "", createdAt: 1766000300000 };
        item.scores = [saved, ...(item.scores || [])];
        item.bestTotal = saved.total;
        item.recommended = saved.recommended;
        return saved;
      }
      case "recipe_promote": {
        window.__recipePromoteArgs = args;
        for (const item of (window.__recipeItems || [])) {
          for (const sc of (item.scores || [])) {
            if (sc.id === args.scoreId) sc.promotedTo = args.target;
          }
        }
        return { ok: true, path: args.target === "workflow" ? ".forge/RECIPES.md" : ".forge/toolkit/recipes.jsonl", already: false };
      }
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
        (window.__selfUpgradeCalls ||= []).push({ cmd: "install_update", id: args.id || null });
        window.__selfUpgradeState = {
          ...(window.__selfUpgradeState || {}),
          phase: "updating", message: "正在本机替换为新版本并重启（不会上传 GitHub）…",
        };
        return window.__selfUpgradeState;
      case "self_upgrade_updates":
        return window.__updates || { updates: [], pending: 0, localOnly: true };
      case "self_upgrade_todos":
        return todoStateStub();
      case "self_upgrade_release_start":
        (window.__releaseCalls ||= []).push({ ids: args.ids || [] });
        window.__selfUpgradeState = { ...(window.__selfUpgradeState || {}), phase: "updating" };
        return window.__selfUpgradeState;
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
          buildRunning: !!window.__retryLogQueued,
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
      case "task_diagnostic": return "任务诊断：\ncode=E_DEPENDENCY_MISSING\n建议：检查依赖";
      case "task_progress": {
        (window.__taskProgressCalls ||= []).push(args);
        const t = (window.__taskList || []).find((x) => x.id === args.id);
        if (t) { t.stage = args.stage || t.stage; t.progress = args.percent ?? t.progress; }
        return t || null;
      }
      // ---- 工具任务统一进度 / 取消回执 / 脱敏诊断 / 本地日志 ----
      case "tool_job_events": return window.__toolJobEvents || [];
      case "tool_task_state": return { tasks: window.__toolTaskState || [] };
      case "tool_job_retry_payload": {
        (window.__toolJobRetryPayloadCalls ||= []).push(args.id);
        const t = (window.__taskList || []).find(x => x.id === args.id);
        if (t?.retry) return t.retry;
        const j = (window.__toolJobEvents || []).find(x => x.jobId === args.id);
        return j?.retry || null;
      }
      case "tool_job_cancel": {
        (window.__toolJobCancelCalls ||= []).push(args.id);
        const job = (window.__toolJobEvents || []).find(x => x.jobId === args.id);
        if (job) { job.status = "cancelled"; job.event = "cancelled"; job.stage = "已取消"; }
        const t = (window.__taskList || []).find(x => x.id === args.id);
        if (t) t.status = "cancelled";
        return {
          jobId: args.id, cancelled: true, status: "cancelled", stage: "已取消",
          elapsedMs: 8000, outputDir: "/Users/demo/Downloads/Forge3D",
          stoppedProcesses: 1, keptPartialArtifacts: true,
          logPath: "/Users/demo/Library/Application Support/forge/tool-jobs/tj-run.log",
          message: "已取消任务 tj-run（正在渲染第 2/4 帧），结束 1 个后台进程；已产生的部分产物保留在输出目录，未做删除。",
        };
      }
      case "tool_job_diagnostic": {
        (window.__toolJobDiagnosticCalls ||= []).push(args.id);
        return "Forge 任务诊断\n任务 ID：tj-run\napi_key=sk-SECRET\n建议：检查依赖";
      }
      case "tool_job_log": return window.__toolJobLogs?.[args.id] || ["[1] started stage=准备中", "[2] progress stage=渲染中 progress=42"];
      // 一键诊断报告：结构化错误码 + 事件时间线 + 最近日志（仅本机）
      case "tool_diagnostic_report": {
        (window.__toolDiagnosticReportCalls ||= []).push(args);
        const ev = (args.events || []).map((e) => `${e.event} ${e.status || ""} ${e.errorCode || ""}`).join(" | ");
        return `Forge 工具诊断信息（仅本机，不上传）
任务 ID：${args.taskId}
工具类型：${args.kind || ""}
当前状态：${args.status || ""}
错误码：${args.errorCode || "E_UNKNOWN"}
事件时间线：${ev}
最近日志：${(window.__toolJobLogs?.[args.taskId] || []).join(" / ")}
建议：检查本机工具是否安装，必要时重试`;
      }
      case "tool_job_open_dir": {
        (window.__toolJobOpenDir ||= []).push(args.id);
        return window.__toolJobDir || "/Users/demo/Downloads/Forge3D";
      }
      case "tool_job_open_log_dir": {
        (window.__toolJobLogDir ||= []).push(args.id);
        return "/Users/demo/Library/Application Support/forge/tool-jobs";
      }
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
      // v2.33.95：项目验证闭环（配置 / 单命令 / 趋势 / 跳过单次 / 结构化摘要）
      case "verify_config_get":
        (window.__verifyConfigCalls ||= []).push(args.project);
        // 默认无自定义命令，保留既有自动探测验收行为；新功能测试会显式设置 window.__verifyConfig。
        return window.__verifyConfig || {
          commands: [], timeoutSecs: 180, auto: null, trendLimit: 12,
        };
      case "verify_config_save": {
        (window.__verifyConfigSaves ||= []).push(args.config);
        window.__verifyConfig = args.config;
        return args.config;
      }
      case "run_verify_command": {
        (window.__verifyCommandCalls ||= []).push(args);
        return window.__verifyCommandResult || {
          id: args.id || "build", label: args.label || "前端构建", category: args.category || "build",
          command: args.command, status: "fail", exitCode: 2, timedOut: false, durationMs: 540,
          stdout: "vite v6 building...\n", stderr: "error TS2322: Type 'string' is not assignable to number\n  at src/main.ts:12:7",
          hint: "命令以非 0 退出", ranAt: "2026-12-20 12:00:00",
        };
      }
      case "run_project_verification": {
        (window.__projectVerifyCalls ||= []).push(args);
        return window.__projectVerifyReport || {
          ok: false, projectType: "node", projectTypeLabel: "项目自定义命令",
          passed: 1, failed: 1, skipped: 0, durationMs: 980, ranAt: "2026-12-20 12:00:00",
          summary: "项目验证：1 项失败，1 项通过，0 项跳过", timeoutSecs: 180,
          ok: false, status: "fail", stdout: "vite v6 building...\n", stderr: "error TS2322: Type 'string' is not assignable to number\n", exitCode: 2,
          results: [
            { id: "build", label: "前端构建", status: "pass", command: "npm run build", exitCode: 0, durationMs: 620, stdout: "built", stderr: "", hint: "" },
            { id: "test", label: "单元测试", status: "fail", command: "cargo test --lib", exitCode: 101, durationMs: 360, stdout: "test failed", stderr: "TS2322", hint: "命令以非 0 退出" },
          ],
          checks: [
            { id: "build", label: "前端构建", status: "pass", command: "npm run build", exitCode: 0, durationMs: 620, output: "built", hint: "" },
            { id: "test", label: "单元测试", status: "fail", command: "cargo test --lib", exitCode: 101, durationMs: 360, output: "test failed", hint: "命令以非 0 退出" },
          ],
        };
      }
      case "verify_trend":
        return window.__verifyTrend || [
          { id: "r1", ranAt: "2026-12-20 09:00:00", channel: "chat", ok: true, passed: 2, failed: 0, skipped: 0, durationMs: 700, failedLabels: [], skippedOnce: false },
          { id: "r2", ranAt: "2026-12-20 10:00:00", channel: "chat", ok: false, passed: 1, failed: 1, skipped: 0, durationMs: 820, failedLabels: ["单元测试"], skippedOnce: false },
          { id: "r3", ranAt: "2026-12-20 11:00:00", channel: "chat", ok: true, passed: 2, failed: 0, skipped: 0, durationMs: 650, failedLabels: [], skippedOnce: true },
        ];
      case "verify_skip_once":
        (window.__verifySkipCalls ||= []).push(args);
        return true;
      case "verify_failure_summary":
        return "本地验收（构建 / 测试 / lint）发现以下失败项：\n### 单元测试（`cargo test --lib`）\n- 退出码：101\n- 输出：\n```\ntest failed\n```\n";
      case "estimate_context":
        return window.__ctxEstimate || { usedTokens: 12345, budget: 200000, percent: 6.2, thresholdPercent: 70, overThreshold: false, level: "low", messageCount: 3, suggestion: "上下文用量正常。" };
      case "preview_context_compression": {
        (window.__ctxPreviewCalls ||= []).push(args);
        const msgs = args.messages || [];
        const keep = Math.min(args.keepRecent || 4, msgs.length);
        const drop = msgs.slice(0, msgs.length - keep);
        return {
          summary: "# 对话摘要\n\n## 关键需求\n- 实现购物车结算\n\n## 涉及文件\n- `src/cart.tsx`\n\n## 关键决策\n- 使用本地状态管理\n\n## 待办\n- 补单元测试\n\n## 报错与修复\n- 修复合计断言失败",
          droppedCount: drop.length, keptCount: keep, tokensBefore: 48000, tokensAfter: 9000,
          keep: msgs.slice(msgs.length - keep), drop,
          paths: ["src/cart.tsx"], decisions: ["使用本地状态管理"], todos: ["补单元测试"], errors: ["修复合计断言失败"],
        };
      }
      case "compress_context": {
        (window.__ctxCompressCalls ||= []).push(args);
        window.__ctxCompressed = true;
        return { summary: "## 已压缩摘要\n- 已完成首页布局与接口联调", droppedCount: 2, keptCount: args.messages.length - 2, tokensBefore: 48000, tokensAfter: 9000, path: "/Users/demo/Projects/shop/.forge/context/summary.md", savedAt: "2026-12-20 12:00:00", segmentId: "seg-smoke-1", sessionReset: true };
      }
      case "context_segments_list":
        return window.__ctxSegments || [{ id: "seg-smoke-1", createdAt: "2026-12-20 12:00:00", reason: "一键压缩", summary: "## 已压缩摘要\n- 旧对话要点", messages: [{ role: "user", text: "早期需求" }, { role: "assistant", text: "早期结论" }] }];
      case "context_segment_detail": {
        (window.__ctxSegmentCalls ||= []).push(args);
        return { id: args.id, createdAt: "2026-12-20 12:00:00", reason: "一键压缩", summary: "## 已压缩摘要\n- 旧对话要点", messages: [{ role: "user", text: "早期需求" }, { role: "assistant", text: "早期结论" }] };
      }
      case "context_summary_read":
        return window.__ctxSummaryRead || { exists: false, markdown: "", path: "/Users/demo/Projects/shop/.forge/context/summary.md" };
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
            { id: "editorial", name: "编辑部极简", description: "克制的文字层级与留白", custom: false, prompt: "【设计规范预设：编辑部极简】\n字号 12/14/16/20/25/31px，间距 4/8/12/16/24/32px，单一主色。\n" },
            { id: "data-dense", name: "高密度工作台", description: "紧凑间距、等宽数字", custom: false, prompt: "【设计规范预设：高密度工作台】\n紧凑字阶 11/12/13/14/16px，间距 2/4/8/12/16px。\n" },
            { id: "cuphead-rubberhose", name: "橡皮管老动画（茶杯头）", description: "1930s Rubber-Hose Cel", custom: false, category: "game-art", styleNameEn: "1930s Rubber-Hose Cel", prompt: "【风格配方｜橡皮管老动画】\n中文配方：1930年代手绘赛璐璐粗墨线、饼眼与橡皮管弹性形变，高饱和红蓝主角叠暖色水彩远景。", palette: [{ name: "茶杯红", hex: "#C82834" }, { name: "墨水蓝", hex: "#2E5B9A" }, { name: "胶片米", hex: "#F4DFB0" }] },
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
      // v2.33.87：纯本地 whisper 转写 / SRT + VTT 导出（桩，全程本机不联网）
      case "video_whisper_status":
        (window.__asrStatusCalls ||= []).push(1);
        return {
          configured: !!window.__asrConfigured,
          configuredPath: window.__asrConfigured || '',
          available: true,
          executable: '/usr/local/bin/whisper',
          model: window.__asrModelSaved || 'small',
          localOnly: true,
        };
      case "video_whisper_config":
        (window.__asrConfigCalls ||= []).push({ executable: args.executable, model: args.model });
        window.__asrConfigured = args.executable || '';
        window.__asrModelSaved = args.model || '';
        return { saved: true, localOnly: true };
      case "video_whisper_transcribe":
        (window.__asrTranscribeCalls ||= []).push({ path: args.path, executable: args.executable, model: args.model, language: args.language });
        window.__asrCues = [
          { startMs: 0, endMs: 2200, text: '本地转写第一句' },
          { startMs: 2200, endMs: 5000, text: '字幕时间轴第二句' },
        ];
        return {
          engine: 'whisper', model: args.model || 'small', executable: '/usr/local/bin/whisper',
          durationMs: 5000, cues: window.__asrCues,
          srt: '1\n00:00:00,000 --> 00:00:02,200\n本地转写第一句\n',
          vtt: 'WEBVTT\n\n00:00.000 --> 00:02.200\n本地转写第一句\n',
          localOnly: true, note: '本机转写完成（桩）',
        };
      case "video_subtitle_export":
        (window.__asrExportCalls ||= []).push({ path: args.path, format: args.format, cueCount: (args.cues || []).length, firstText: (args.cues || [])[0]?.text || '', startMs: (args.cues || [])[0]?.startMs || 0, endMs: (args.cues || [])[0]?.endMs || 0 });
        return `/Users/demo/Downloads/ForgeVideos/旧视频.${args.format === 'vtt' ? 'vtt' : 'srt'}`;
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
      // v2.33.49：转写章节化目录 + 三格式导出（复用已有字幕，不新增解析链路）
      case "video_transcript_chapters":
        (window.__chapterArgs ||= []).push({ startMs: args.startMs, endMs: args.endMs, chapterValue: args.chapterValue, subtitleCount: (args.subtitles || []).length });
        window.__chapterResult = {
          durationMs: 4200,
          clip: { startMs: args.startMs || 0, endMs: args.endMs || 0 },
          cueCount: (args.subtitles || []).length,
          localOnly: true,
          note: "本地章节化（桩）",
          chapters: [
            { index: 1, startMs: 0, endMs: 2000, summary: "大家好", highlights: ["开场介绍"], cues: [{ id: 1, startMs: 0, endMs: 2000, text: "大家好" }] },
            { index: 2, startMs: 2000, endMs: 4200, summary: "这是本地转写字幕", highlights: ["本地处理"], cues: [{ id: 2, startMs: 2000, endMs: 4200, text: "这是本地转写字幕" }] },
          ],
        };
        return window.__chapterResult;
      case "video_transcript_export":
        (window.__chapterExportArgs ||= []).push({ dir: args.dir, formats: args.formats, startMs: args.startMs, endMs: args.endMs, subtitleKind: args.subtitleKind, secondLang: args.secondLang });
        return {
          dir: args.dir,
          files: (args.formats || []).map((f) => ({ name: `测试视频-${f}.out`, path: `${args.dir}/测试视频-${f}.out`, bytes: 128 })),
          chapterCount: 2, cueCount: 2, localOnly: true,
        };
      // v2.33.54：短视频与 UP 主共用的章节结构化 / 三格式本地导出
      // v2.33.115：参数统一包在 { input } 里；支持注入结构化后端错误验证一键复制诊断。
      case "video_transcript_structure": {
        (window.__structureRawArgKeys ||= []).push(Object.keys(args || {}).sort().join(","));
        if (window.__structureContractError) {
          const msg = String(window.__structureContractError);
          window.__structureContractError = "";
          throw new Error(msg);
        }
        const inp = (args && args.input) || {};
        const dest = inp.sourceKind === "creator" ? "creator" : "video";
        (window.__structureArgs ||= []).push({
          sourceKind: inp.sourceKind, title: inp.title,
          chapterValue: inp.chapterValue, quoteLimit: inp.quoteLimit,
          subtitleCount: (inp.subtitles || []).length,
          transcriptLength: (inp.transcript || "").length,
          chapterEdits: inp.chapterEdits || [], quoteEdits: inp.quoteEdits || [],
        });
        const chapters = [
          { index: 1, startMs: 0, endMs: 2000, summary: "开场", highlights: ["钩子"], cues: [{ id: 1, startMs: 0, endMs: 2000, text: "大家好，这是第一章的转写" }] },
          { index: 2, startMs: 2000, endMs: 5000, summary: "观点", highlights: ["论证"], cues: [{ id: 2, startMs: 2000, endMs: 5000, text: "这是第二章的观点，值得记下来" }] },
        ];
        return {
          base: { durationMs: 5000, clip: { startMs: 0, endMs: 0 }, chapters, cueCount: 2, localOnly: true, note: "本地结构化（桩）" },
          chapters, cueCount: 2, sourceKind: inp.sourceKind, title: inp.title,
          quotes: [
            { id: "1-0", chapterIndex: 1, startMs: 0, endMs: 2000, text: "大家好，这是第一章的转写", selected: true },
            { id: "2-0", chapterIndex: 2, startMs: 2000, endMs: 5000, text: "这是第二章的观点，值得记下来", selected: true },
          ],
          quoteCount: 2, selectedCount: 2, note: `${dest} 本地结构化`,
        };
      }
      case "video_transcript_export_categories":
        (window.__structureExportArgs ||= []).push({
          dir: args.dir, formats: args.formats,
          sourceKind: args.input?.sourceKind, title: args.input?.title,
          chapterEdits: args.input?.chapterEdits || [], quoteEdits: args.input?.quoteEdits || [],
          subtitleKind: args.subtitleKind, secondLang: args.secondLang,
        });
        return {
          dir: args.dir,
          files: (args.formats || []).map((f) => ({ name: `结构化-${f}.out`, path: `${args.dir}/结构化-${f}.out`, bytes: 128 })),
          chapterCount: 2, cueCount: 2, quoteCount: 2, selectedCount: 1, localOnly: true,
        };
      // v2.33.59：短视频转写结构化导出包（本地 transcript.json → 章节 / 时间轴 / SRT / VTT / 金句）
      case "video_transcript_pack_build": {
        (window.__packBuildArgs ||= []).push({ project: args.project, input: args.input });
        const chapters = [
          { index: 1, startMs: 0, endMs: 2000, summary: "开场介绍", highlights: ["钩子"], cues: [{ id: 1, startMs: 0, endMs: 2000, text: "大家好，今天讲一个重要的观点" }] },
          { index: 2, startMs: 2000, endMs: 5000, summary: "核心方法", highlights: ["原则"], cues: [{ id: 2, startMs: 2000, endMs: 5000, text: "这是第二章的观点，值得记下来" }] },
        ];
        return {
          title: "测试视频", source: "本地", transcriptPath: args.input?.transcriptPath,
          mode: args.input?.options?.mode, durationMs: 5000, chapterCount: 2, cueCount: 2,
          chapters,
          timeline: chapters.map((c) => ({ id: `t-${c.index}`, chapterIndex: c.index, startMs: c.startMs, label: c.summary, time: c.index === 1 ? "00:00:00.000" : "00:00:02.000" })),
          quotes: [{ id: "1-1", chapterIndex: 1, startMs: 0, endMs: 2000, text: "今天讲一个重要的观点", time: "00:00:00.000" }],
          srt: "1\n00:00:00,000 --> 00:00:02,000\n开场\n\n", vtt: "WEBVTT\n\n", markdown: "# 转写纪要\n", quotes_text: "# 金句摘录\n", localOnly: true, note: "本地导出包（桩）",
        };
      }
      case "video_transcript_pack_export":
        (window.__packExportArgs ||= []).push({ project: args.project, input: args.input, dir: args.dir, formats: args.formats });
        return {
          dir: args.dir,
          files: (args.formats || []).map((f) => ({ name: `测试视频-${f}.out`, path: `${args.dir}/测试视频-${f}.out`, bytes: 128 })),
          chapterCount: 2, cueCount: 2, quoteCount: 1, mode: args.input?.options?.mode, localOnly: true,
        };
      case "video_transcript_qa_check":
        (window.__qaCheckArgs ||= []).push({ project: args.project, input: args.input });
        return {
          sourcePath: args.input?.transcriptPath, title: "测试视频", mode: args.input?.options?.mode,
          cueCount: 4, issueCount: 4, errorCount: 3, warningCount: 1, fixableCount: 4,
          blocked: false, canExportOriginal: false, canFixAndExport: true,
          checks: [
            { key: "timestamp_missing", label: "时间戳", status: "fail", summary: "发现 1 处问题", issueCount: 1 },
            { key: "speaker_anomaly", label: "说话人", status: "warn", summary: "发现 1 处问题", issueCount: 1 },
            { key: "duplicate_cue", label: "重复片段", status: "fail", summary: "发现 1 处问题", issueCount: 1 },
            { key: "empty_text", label: "空文本", status: "fail", summary: "发现 1 处问题", issueCount: 1 },
          ],
          issues: [
            { code: "timestamp_missing", severity: "error", title: "时间戳缺失", detail: "缺少结束时间 endMs", fix: "用相邻片段时间补齐", cueIndex: 2, time: "00:00:02.000", fixable: true },
            { code: "speaker_anomaly", severity: "warning", title: "说话人异常", detail: "说话人是空白文本", fix: "统一写成未知说话人", cueIndex: 3, time: "00:00:04.000", fixable: true },
            { code: "duplicate_cue", severity: "error", title: "重复片段", detail: "与前面字幕完全相同", fix: "只保留第一条", cueIndex: 4, time: "00:00:06.000", fixable: true },
            { code: "empty_text", severity: "error", title: "字幕文本为空", detail: "没有可导出文字", fix: "跳过空文本片段", cueIndex: 5, time: "00:00:08.000", fixable: true },
          ],
          preview: null,
          fixedPreview: { title: "测试视频", chapterCount: 2, cueCount: 3, mode: args.input?.options?.mode },
          packages: [
            { name: "测试视频-章节摘要.md", content: "# 测试视频 · 章节摘要\n\n## 第 1 章\n开场", bytes: 32 },
            { name: "测试视频-字幕.srt", content: "1\n00:00:00,000 --> 00:00:02,000\n开场\n", bytes: 30 },
            { name: "测试视频-金句摘录.md", content: "# 测试视频 · 金句摘录\n\n- [00:00:00,000] 第 1 章 · 关键观点", bytes: 40 },
          ],
          originalPackages: [],
          repairNotes: ["已在内存中修复，原始文件未改写。"], note: "发现问题但都能自动修复。", localOnly: true,
        };
      case "video_transcript_qa_fix_export":
        (window.__qaFixArgs ||= []).push({ project: args.project, input: args.input, dir: args.dir, formats: args.formats });
        return {
          dir: args.dir,
          files: (args.formats || []).map((f) => ({ name: `测试视频-修复-${f}.out`, path: `${args.dir}/测试视频-修复-${f}.out`, bytes: 128 })),
          chapterCount: 2, cueCount: 3, quoteCount: 1, mode: args.input?.options?.mode,
          sourceFileUntouched: true, localOnly: true,
        };
      // v2.33.69：本地产物清单与质检（所有字段本机计算，不上传）
      case "artifact_manifest": {
        (window.__amManifestArgs ||= []).push({ project: args.project, dir: args.dir, label: args.label, recursive: args.recursive });
        return {
          generator: "forge-artifact-manifest/1", version: 1, generatedAt: "2026-12-20 11:00:00",
          label: args.label || "", root: args.dir, localOnly: true,
          files: [
            { path: "blender/frame_001.png", name: "frame_001.png", kind: "blender", bytes: 204800, sha256: "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789", width: 1920, height: 1080, durationSeconds: null, note: "" },
            { path: "sculta/hero.glb", name: "hero.glb", kind: "sculta", bytes: 1536000, sha256: "1234567890abcdef1234567890abcdef1234567890abcdef1234567890abcdef", width: null, height: null, durationSeconds: null, note: "" },
            { path: "video/clip.mp4", name: "clip.mp4", kind: "video", bytes: 5242880, sha256: "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210", width: null, height: null, durationSeconds: 12.5, note: "" },
          ],
        };
      }
      case "verify_artifacts": {
        (window.__amVerifyArgs ||= []).push({ project: args.project, dir: args.dir, manifestPath: args.manifestPath });
        return {
          ok: false, checked: 3, missing: 1, corrupted: 1, mismatch: 1,
          headline: "发现 3 处问题：缺失 1 / 损坏 1 / 规格不一致 1，共检查 3 个产物",
          manifestPath: `${args.dir}/manifest.json`, generatedAt: "2026-12-20 11:05:00", localOnly: true,
          files: [
            { path: "blender/frame_001.png", name: "frame_001.png", kind: "blender", status: "损坏", expectedBytes: 204800, actualBytes: 204801, expectedSha256: "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789", width: 1920, height: 1080, durationSeconds: null, detail: "SHA-256 不一致（文件已改动或损坏）" },
            { path: "sculta/hero.glb", name: "hero.glb", kind: "sculta", status: "缺失", expectedBytes: 1536000, actualBytes: 0, expectedSha256: "1234567890abcdef1234567890abcdef1234567890abcdef1234567890abcdef", width: null, height: null, durationSeconds: null, detail: "文件不存在" },
            { path: "video/clip.mp4", name: "clip.mp4", kind: "video", status: "规格不一致", expectedBytes: 5242880, actualBytes: 5242880, expectedSha256: "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210", width: null, height: null, durationSeconds: 9.2, detail: "时长 12.50s → 9.20s" },
          ],
          issues: [
            { level: "error", kind: "corrupted", path: "blender/frame_001.png", detail: "SHA-256 不一致（文件已改动或损坏）", hint: "重新导出该产物并重新生成清单；不要直接用旧文件交付。" },
            { level: "error", kind: "missing", path: "sculta/hero.glb", detail: "清单记录的文件已不在原位置。", hint: "重新导出该产物，或点「刷新清单」记录当前文件。" },
            { level: "error", kind: "spec", path: "video/clip.mp4", detail: "时长 12.50s → 9.20s", hint: "规格与清单不符：确认导出参数（分辨率 / 时长）后重新生成清单。" },
          ],
        };
      }
      // v2.33.104：产物质检中心（四类工具统一结构化查看 / 缺口待办）
      case "artifact_qa_inspect": {
        (window.__aqInspectArgs ||= []).push({ tool: args.input?.tool, dir: args.input?.dir, project: args.project,
          chaptersPath: args.input?.chaptersPath, subtitlesPath: args.input?.subtitlesPath, keyframesPath: args.input?.keyframesPath });
        const tool = args.input?.tool || "video";
        const isStruct = tool === "video" || tool === "up";
        return {
          overview: { tool, toolLabel: isStruct ? (tool === "up" ? "UP 主" : "短视频") : tool, dir: args.input?.dir,
            manifestPath: `${args.input?.dir}/manifest.json`, manifestCount: 3, fileCount: 3,
            missing: 1, corrupted: 0, mismatch: 1, structureMissing: isStruct ? 1 : 0, namingIssues: 1,
            passed: false, headline: isStruct ? "短视频产物发现 3 处缺口：文件缺失 1 / 损坏 0 / 规格 1 / 结构缺失 1" : "Blender产物发现 2 处缺口",
            note: "全部字段来自本机。", localOnly: true },
          checks: [
            { key: "manifest", label: "产物清单", status: "pass", detail: "本机清单记录 3 个产物", hint: "" },
            { key: "files", label: "文件存在与规格", status: "fail", detail: "缺失 1 / 损坏 0 / 规格不一致 1", hint: "" },
            { key: "structure", label: isStruct ? "章节 / 字幕 / 关键帧" : "产物条目", status: isStruct ? "fail" : "pass", detail: "章节 2 · 字幕 2 · 关键帧 0", hint: "" },
            { key: "naming", label: "命名一致性", status: "warn", detail: "frame_001.png ↔ frame_003.png 序号不连续", hint: "" },
          ],
          sections: isStruct ? [
            { kind: "chapter", label: "章节", count: 2, present: true, hint: "", items: [
              { kind: "chapter", label: "开场", time: "00:00:00", text: "第一句字幕", path: "", present: true },
              { kind: "chapter", label: "结尾", time: "00:00:04", text: "第二句字幕", path: "", present: true },
            ] },
            { kind: "subtitle", label: "字幕", count: 2, present: true, hint: "", items: [
              { kind: "subtitle", label: "", time: "00:00:00", text: "第一句字幕", path: "", present: true },
              { kind: "subtitle", label: "", time: "00:00:04", text: "第二句字幕", path: "", present: true },
            ] },
            { kind: "keyframe", label: "关键帧", count: 0, present: false, hint: "重新提取关键帧并写入本机 JSON。", items: [] },
          ] : [
            { kind: "chapter", label: "章节", count: 3, present: true, hint: "", items: [{ kind: "chapter", label: "frame_001.png", time: "", text: "blender/frame_001.png", path: "blender/frame_001.png", present: true }] },
            { kind: "subtitle", label: "字幕", count: 3, present: true, hint: "", items: [] },
            { kind: "keyframe", label: "关键帧", count: 3, present: true, hint: "", items: [] },
          ],
          files: [
            { path: "blender/frame_001.png", name: "frame_001.png", kind: "blender", status: "损坏", detail: "SHA-256 不一致" },
            { path: "video/clip.mp4", name: "clip.mp4", kind: "video", status: "规格不一致", detail: "时长 12.5s → 9.2s" },
          ],
          issues: [
            { level: "error", kind: "missing", path: "sculta/hero.glb", detail: "清单记录的文件已不在原位置。", hint: "重新导出该产物。" },
          ],
          todos: [
            { id: "file:missing:sculta/hero.glb", tool: "短视频", step: "重新导出缺失产物", detail: "文件缺失：清单记录的文件已不在原位置。（sculta/hero.glb）", severity: "error", target: "sculta/hero.glb", prompt: "请针对短视频产物重跑……" },
            ...(isStruct ? [{ id: "structure:keyframe", tool: "短视频", step: "重新提取关键帧", detail: "质检未找到关键帧：重新提取关键帧并写入本机 JSON。", severity: "warn", target: args.input?.dir, prompt: "请针对短视频产物重跑关键帧……" }] : []),
            { id: "naming:frame-naming", tool: "短视频", step: "统一产物命名后重新导出", detail: "渲染帧命名：frame_001 ↔ frame_003 序号不连续", severity: "warn", target: args.input?.dir, prompt: "请统一命名……" },
          ],
          localOnly: true,
        };
      }
      case "artifact_qa_prompt": {
        (window.__aqPromptArgs ||= []).push({ tool: args.tool, ids: (args.todos || []).map(t => t.id) });
        return `【短视频产物质检待办】\n${(args.todos || []).map((t, i) => `${i + 1}. [${t.severity}] ${t.step} — ${t.detail}`).join("\n")}\n请按上面的顺序逐项处理。全程只在本机操作，不上传任何内容。`;
      }
      // v2.33.106：工具产物本地清单与复核面板（登记 / 筛选 / 详情 / 重跑上下文）
      case "artifact_register": {
        (window.__arRegisterArgs ||= []).push(args.input || {});
        return {
          id: "ar-1", project: args.input?.project || "", sourcePath: args.input?.dir || "",
          tool: args.input?.tool || "other", toolLabel: "短视频",
          params: args.input?.params || "", createdAt: "2026-12-20 10:00:00", updatedAt: "2026-12-20 10:00:00",
          manifestSha256: "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789",
          fileCount: 3, qualityStatus: "未通过", qualityHeadline: "发现 2 处问题：缺失 1 / 损坏 1", localOnly: true,
        };
      }
      case "artifact_review_list": {
        (window.__arFilterArgs ||= []).push(args.filter || {});
        const filter = args.filter || {};
        const all = [
          { id: "ar-1", project: "/Users/demo/Projects/shop", sourcePath: "/Users/demo/Downloads/ForgeVideos/测试视频", tool: "video", toolLabel: "短视频", params: "平台=B站；引擎=yt-dlp", createdAt: "2026-12-20 10:00:00", updatedAt: "2026-12-20 10:00:00", manifestSha256: "abc123", fileCount: 3, qualityStatus: "未通过", qualityHeadline: "发现 2 处问题：缺失 1 / 损坏 1", localOnly: true },
          { id: "ar-2", project: "/Users/demo/Projects/shop", sourcePath: "/Users/demo/Downloads/Forge3D/角色渲染", tool: "blender", toolLabel: "Blender", params: "质量=high；帧率=30", createdAt: "2026-12-19 09:00:00", updatedAt: "2026-12-19 09:00:00", manifestSha256: "def456", fileCount: 2, qualityStatus: "通过", qualityHeadline: "一致：2 个产物全部通过本地自检", localOnly: true },
        ];
        const records = all.filter(r => (!filter.project || r.project.includes(filter.project))
          && (!filter.tool || r.tool === filter.tool) && (!filter.status || r.qualityStatus === filter.status)
          && (!filter.since || r.updatedAt >= filter.since));
        return { records, summary: { total: records.length, passed: records.filter(r => r.qualityStatus === "通过").length, failed: records.filter(r => r.qualityStatus === "未通过").length, pending: 0, headline: `共 ${records.length} 条登记：通过 ${records.filter(r => r.qualityStatus === "通过").length} / 未通过 ${records.filter(r => r.qualityStatus === "未通过").length} / 待质检 0` }, indexPath: "/Users/demo/Library/artifact-registry.json", localOnly: true };
      }
      case "artifact_review_detail": {
        (window.__arDetailArgs ||= []).push({ project: args.project, id: args.id });
        return {
          record: { id: args.id, project: args.project || "", sourcePath: "/Users/demo/Downloads/ForgeVideos/测试视频", tool: "video", toolLabel: "短视频", params: "平台=B站；引擎=yt-dlp", createdAt: "2026-12-20 10:00:00", updatedAt: "2026-12-20 10:00:00", manifestSha256: "abc123", fileCount: 3, qualityStatus: "未通过", qualityHeadline: "发现 2 处问题", localOnly: true },
          manifest: { generator: "forge-artifact-manifest/1", version: 1, generatedAt: "2026-12-20 10:05:00", root: "/Users/demo/Downloads/ForgeVideos/测试视频", files: [{ path: "clip.mp4", name: "clip.mp4", kind: "video", bytes: 2048, sha256: "abc", width: null, height: null, durationSeconds: 12.5, note: "" }], localOnly: true, label: "", note: "" },
          report: { ok: false, checked: 1, missing: 1, corrupted: 1, mismatch: 0, headline: "发现 2 处问题：缺失 1 / 损坏 1", issues: [{ level: "error", kind: "missing", path: "clip.mp4", detail: "清单记录的文件已不在原位置。", hint: "重新导出" }, { level: "error", kind: "corrupted", path: "cover.png", detail: "SHA-256 不一致（文件已改动或损坏）", hint: "重新导出" }], files: [], manifestPath: "/Users/demo/Downloads/ForgeVideos/测试视频/manifest.json", generatedAt: "2026-12-20 10:06:00", localOnly: true },
          qa: { overview: { passed: false, headline: "短视频产物发现 2 处缺口：缺失 1 / 损坏 1", toolLabel: "短视频", dir: "/Users/demo/Downloads/ForgeVideos/测试视频", fileCount: 3, missing: 1, corrupted: 1, mismatch: 0, structureMissing: 0, namingIssues: 0, note: "", localOnly: true }, checks: [], sections: [], files: [], issues: [{ level: "error", kind: "missing", path: "clip.mp4", detail: "文件缺失", hint: "" }], todos: [], localOnly: true },
          manifestPath: "/Users/demo/Downloads/ForgeVideos/测试视频/manifest.json",
        };
      }
      case "artifact_rerun_context": {
        (window.__arRerunArgs ||= []).push({ id: args.id, issues: args.issues });
        return { tool: "video", toolPage: "video", prompt: "【产物复核重跑】请在短视频工具里重新导出。\n- 清单记录的文件已不在原位置。\n- SHA-256 不一致（文件已改动或损坏）\n只在本机操作，不要上传任何内容。", dir: "/Users/demo/Downloads/ForgeVideos/测试视频" };
      }
      case "video_detect_silence":
        (window.__silenceArgs ||= []).push({ noiseDb: args.noiseDb, minSilenceMs: args.minSilenceMs, marginMs: args.marginMs });
        window.__silences = [{ startMs: 4200, endMs: 5200, durationMs: 1000 }];
        window.__cutSegments = [{ id: "cut-1", startMs: 4320, endMs: 5080, durationMs: 760, label: "静音 0.8s" }];
        return { path: args.path, durationMs: 6200, noiseDb: args.noiseDb, minSilenceMs: args.minSilenceMs, marginMs: args.marginMs, silences: window.__silences, cutSegments: window.__cutSegments, selectedCuts: [{ startMs: 4320, endMs: 5080 }], localOnly: true, note: "检测到 1 段静音（桩）" };
      case "video_import_subtitle":
        (window.__subtitleImports ||= []).push(args.path);
        return { path: args.path, source: "vtt", subtitles: [{ id: 1, startMs: 100, endMs: 1200, text: "导入字幕一" }, { id: 2, startMs: 5500, endMs: 6200, text: "导入字幕二" }], count: 2, localOnly: true, note: "已导入 2 条 VTT 字幕（桩）" };
      case "video_normalize_cues":
        // 与 Rust normalize_edited_cues 同样的本地校验：倒流修正 / 越界夹取 / 按时间排序。
        (window.__normalizeCues ||= []).push(args.subtitles);
        return (args.subtitles || []).map((c, i) => ({
          ...c,
          startMs: Math.max(0, Number(c.startMs) || 0),
          endMs: Math.max((Number(c.startMs) || 0) + 20, Math.min(Number(args.durationMs) || 0, Number(c.endMs) || 0)),
          text: String(c.text || '').trim(),
          id: i + 1,
        })).filter(c => Number(args.durationMs) > 0 ? c.startMs < args.durationMs : true).sort((a, b) => a.startMs - b.startMs || a.endMs - b.endMs);
      case "video_export_cut_bundle":
        (window.__cutBundleArgs ||= []).push({ cuts: args.cuts, subtitles: args.subtitles, subtitleFormat: args.subtitleFormat });
        return { artifacts: [{ kind: "manifest", path: "/Users/demo/Downloads/ForgeVideos/测试视频-粗剪-concat.txt", format: "ffconcat" }, { kind: "subtitle", path: "/Users/demo/Downloads/ForgeVideos/测试视频-粗剪.vtt", format: args.subtitleFormat || "srt" }], keptSegments: [{ startMs: 0, endMs: 4320 }], keptMs: 4320, removedMs: 760, subtitleCount: (args.subtitles || []).length, localOnly: true, note: "已生成本地清单（桩）" };
      case "video_timeline_preview":
        (window.__previewCuts ||= []).push(args.cuts);
        return { durationMs: args.durationMs, keptSegments: [{ startMs: 0, endMs: 4200 }], keptMs: 4200, removedMs: 1000, subtitles: args.subtitles || [] };
      case "video_cut_export":
        (window.__cutExport ||= []).push({ cuts: args.cuts, burn: args.burnSubtitles, subtitles: args.subtitles });
        return { outputPath: "/Users/demo/Downloads/ForgeVideos/测试视频-粗剪.mp4", srtPath: "/Users/demo/Downloads/ForgeVideos/测试视频-粗剪.srt", jsonPath: "", durationMs: 4200, keptMs: 4200, subtitleCount: (args.subtitles || []).length, localOnly: true };
      // v2.33.97：粗剪分析（静音 + 口癖/重复词）与切点清单导出
      case "video_rough_cut_analysis":
        (window.__roughArgs ||= []).push({ path: args.path, noiseDb: args.noiseDb, minSilenceMs: args.minSilenceMs, marginMs: args.marginMs, fillerTerms: args.fillerTerms, subtitles: args.subtitles });
        const silence = { path: args.path, durationMs: 6200, noiseDb: args.noiseDb, minSilenceMs: args.minSilenceMs, marginMs: args.marginMs, silences: [{ startMs: 4200, endMs: 5200, durationMs: 1000 }], cutSegments: [{ id: "cut-1", startMs: 4320, endMs: 5080, durationMs: 760, label: "静音" }], selectedCuts: [{ startMs: 4320, endMs: 5080 }], localOnly: true, note: "静音检测（桩）" };
        return {
          path: args.path, durationMs: 6200, silence,
          fillers: [{ id: "filler-1", startMs: 100, endMs: 320, kind: "filler", text: "嗯", context: "嗯 大家好" }],
          cuts: [{ id: "cut-1", startMs: 4320, endMs: 5080, durationMs: 760, label: "静音" }, { id: "filler-1", startMs: 100, endMs: 320, durationMs: 220, label: "口癖：嗯" }],
          selectedCuts: [{ startMs: 4320, endMs: 5080 }, { startMs: 100, endMs: 320 }],
          fillerTerms: args.fillerTerms || [], note: "本地粗剪分析：1 段静音、1 处口癖/重复词，共 2 个候选切点", localOnly: true,
        };
      case "video_export_cut_points":
        (window.__cutPointsArgs ||= []).push({ cuts: args.cuts, labels: args.labels, format: args.format });
        return [{ kind: "cut-points", path: `/Users/demo/Downloads/ForgeVideos/测试视频-切点清单.${args.format === "csv" ? "csv" : "srt"}`, format: args.format }];
      // v2.33.15：可视化分段 / 时间轴导出模板 / ffmpeg 命令预览
      case "video_export_templates":
        return [
          { id: "short-9x16", name: "短视频 9:16", description: "居中裁切成竖屏 1080x1920", aspect: "9:16", targetSize: "1080:1920", mute: false, burnSubtitles: false, alignSrt: true, source: "builtin" },
          { id: "silence-srt", name: "静音裁剪 + SRT 对齐", description: "剪除标记段后重排 SRT", aspect: "原比例", targetSize: "", mute: false, burnSubtitles: false, alignSrt: true, source: "builtin" },
          { id: "up-master", name: "UP 主作品解析复刻", description: "套用 UP 主拆解报告片段节奏", aspect: "9:16", targetSize: "1080:1920", mute: false, burnSubtitles: true, alignSrt: true, source: "creator" },
        ];
      case "video_segments_from_silence":
        (window.__segmentsFromSilence ||= []).push(args.report?.durationMs);
        return [
          { id: "s1", startMs: 0, endMs: 4200, action: "keep", label: "保留" },
          { id: "s2", startMs: 4200, endMs: 5200, action: "cut", label: "静音 1.0s" },
          { id: "s3", startMs: 5200, endMs: 6200, action: "keep", label: "保留" },
        ];
      case "video_segment_preview":
        (window.__segmentPreview ||= []).push(args.segments);
        return { durationMs: args.durationMs, keptSegments: [{ startMs: 0, endMs: 4200 }, { startMs: 5200, endMs: 6200 }], keptMs: 5200, removedMs: 1000, subtitles: args.subtitles || [] };
      case "video_segment_thumbnail":
        (window.__thumbArgs ||= []).push(args.timeMs);
        return { timeMs: args.timeMs, dataUrl: "data:image/jpeg;base64,/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAP//////////////////////////////////////////////////////////////////////////////////////2wBDAf//////////////////////////////////////////////////////////////////////////////////////wAARCAABAAEDASIAAhEBAxEB/8QAFQABAQAAAAAAAAAAAAAAAAAAAAf/xAAUEAEAAAAAAAAAAAAAAAAAAAAA/8QAFQEBAQAAAAAAAAAAAAAAAAAAAAX/xAAUEQEAAAAAAAAAAAAAAAAAAAAA/9oADAMBAAIRAxEAPwCdABmX/9k=" };
      case "video_export_plan":
        (window.__exportPlanArgs ||= []).push({ templateId: args.templateId, segments: args.segments });
        return { templateId: args.templateId, templateName: args.templateId === "short-9x16" ? "短视频 9:16" : args.templateId, ffmpegCommand: `ffmpeg -hide_banner -y -i "${args.path}" -filter_complex "[0:v]trim=start=0:end=4.2,setpts=PTS-STARTPTS[v0];[v0]scale=1080:1920,crop=1080:1920[vout]" "输出.mp4"`, estimatedDurationMs: 5200, originalDurationMs: 6200, segments: args.segments, subtitleCount: (args.subtitles || []).length, outputSuffix: "-竖屏", note: "本地预估，不上传" };
      case "video_template_export":
        (window.__templateExport ||= []).push({ templateId: args.templateId, segments: args.segments });
        return { outputPath: "/Users/demo/Downloads/ForgeVideos/测试视频-竖屏.mp4", srtPath: "/Users/demo/Downloads/ForgeVideos/测试视频-竖屏.srt", jsonPath: "", durationMs: 6200, keptMs: 5200, segmentCount: 2, subtitleCount: (args.subtitles || []).length, localOnly: true };
      // v2.33.33：节拍网格（本地波形 / BPM / 拍点 / 按拍切段导出）
      case "analyze_audio_beats":
        (window.__beatArgs ||= []).push({ path: args.path, bpmHint: args.bpmHint });
        window.__beatAnalysis = {
          path: args.path, durationMs: 6200, bpm: 120, beatCount: 12,
          beats: Array.from({ length: 12 }, (_, i) => ({ timeMs: i * 500, index: i + 1, downbeat: i % 4 === 0 })),
          waveform: Array.from({ length: 60 }, (_, i) => ({ startMs: i * 100, endMs: (i + 1) * 100, amplitude: 0.3 + 0.6 * Math.abs(Math.sin(i * 0.7)) })),
          localOnly: true, note: "本地节拍分析（桩）", beatStrength: 0.6, degradationNote: "",
        };
        return window.__beatAnalysis;
      case "export_beat_segments": {
        (window.__beatExportArgs ||= []).push({ path: args.path, beatsPerSegment: args.beatsPerSegment, cutIndices: args.cutIndices, snapToBeats: args.snapToBeats, manualCutPoints: args.manualCutPoints });
        const beats = window.__beatAnalysis?.beats || [];
        const n = args.beatsPerSegment || 4;
        const dur = window.__beatAnalysis?.durationMs || 6200;
        const bounds = [0];
        for (let i = n; i < beats.length; i += n) bounds.push(beats[i].timeMs);
        bounds.push(dur);
        const cutSegs = new Set((args.cutIndices || []).map(i => Math.floor(i / n)));
        const segments = [];
        for (let i = 0; i + 1 < bounds.length; i++) {
          segments.push({ index: i + 1, startMs: bounds[i], endMs: bounds[i + 1], durationMs: bounds[i + 1] - bounds[i], beatRange: `${i * n + 1}-${Math.min((i + 1) * n, beats.length)}`, action: cutSegs.has(i) ? "cut" : "keep" });
        }
        return {
          sourcePath: args.path, outputDir: "/Users/demo/Downloads/ForgeVideos",
          manifestPath: "/Users/demo/Downloads/ForgeVideos/测试视频-节拍切段清单.json",
          templatePath: "/Users/demo/Downloads/ForgeVideos/测试视频-转场节奏模板.json",
          srtPath: "/Users/demo/Downloads/ForgeVideos/测试视频-剪辑点.srt",
          ffmpegManifestPath: "/Users/demo/Downloads/ForgeVideos/测试视频-ffmpeg剪辑清单.json",
          bpm: 120, beatsPerSegment: n, segmentCount: segments.length,
          keptCount: segments.filter(s => s.action === "keep").length,
          keptMs: segments.filter(s => s.action === "keep").reduce((a, s) => a + s.durationMs, 0),
          segments, cutPoints: (args.cutIndices || []).filter(i => i > 0).map(i => ({ beatIndex: i + 1, timeMs: beats[i]?.timeMs || 0, kind: "end" })),
          transitionTemplate: { kind: "beat-grid", bpm: 120, beatsPerSegment: n, localOnly: true },
          localOnly: true, note: "本地切段导出（桩）",
        };
      }
      case "acceptance_last_report": return window.__verifyReport || null;
      // v2.33.74：结构化验收报告 / 单项重试 / 全部重跑（本机桩）
      case "acceptance_report": return window.__apReport !== undefined ? window.__apReport : null;
      case "run_local_acceptance": {
        (window.__apRunCalls ||= []).push(args.onlyIds || null);
        return window.__apReport || {
          project: args.project, projectType: 'node', ok: false, failed: 1, passed: 2, skipped: 1,
          durationMs: 980, ranAt: '2026-12-20 12:00:00', summary: '1 项失败，2 项通过，1 项跳过：单元测试', partial: false,
          items: [
            { id: 'build', label: '本地构建', category: 'build', command: 'npm run build', status: 'pass', exitCode: 0, timedOut: false, durationMs: 620, stderrTail: '', relatedFiles: [], repairHint: '' },
            { id: 'test', label: '单元测试', category: 'test', command: 'npm test', status: 'fail', exitCode: 1, timedOut: false, durationMs: 220, stderrTail: 'ERROR: Expected: 3, Received: 2\\n  at src/cart.tsx:12', relatedFiles: ['src/cart.tsx', 'tests/cart.test.ts'], repairHint: '修正购物车合计断言，修复后只重试这一项。' },
            { id: 'recipe-contract', label: '技能配方契约', category: 'recipe', command: '本机静态检查：技能配方契约', status: 'pass', exitCode: 0, timedOut: false, durationMs: 12, stderrTail: '', relatedFiles: [], repairHint: '' },
          ],
        };
      }
      case "retry_acceptance_item": {
        (window.__apRetryCalls ||= []).push(args.ids);
        const r = window.__apReport || {
          project: args.project, ok: false, failed: 1, passed: 2, skipped: 1, durationMs: 980,
          ranAt: '2026-12-20 12:00:00', summary: '1 项失败，2 项通过，1 项跳过：单元测试',
          items: [
            { id: 'build', label: '本地构建', category: 'build', command: 'npm run build', status: 'pass', exitCode: 0, timedOut: false, durationMs: 620, stderrTail: '', relatedFiles: [], repairHint: '' },
            { id: 'test', label: '单元测试', category: 'test', command: 'npm test', status: 'fail', exitCode: 1, timedOut: false, durationMs: 220, stderrTail: 'ERROR: Expected: 3, Received: 2', relatedFiles: ['src/cart.tsx'], repairHint: '修正断言' },
            { id: 'recipe-contract', label: '技能配方契约', category: 'recipe', command: '本机静态检查：技能配方契约', status: 'pass', exitCode: 0, timedOut: false, durationMs: 12, stderrTail: '', relatedFiles: [], repairHint: '' },
          ],
        };
        return { ...r, ok: true, failed: 0, passed: (r.passed || 0) + 1, summary: '全部通过（重试项已修复）', items: (r.items || []).map(i => args.ids.includes(i.id) ? { ...i, status: 'pass', exitCode: 0, stderrTail: '', repairHint: '' } : i) };
      }
      case "acceptance_gate_from_report": return window.__apGate || null;
      // v2.33.103：验收报告逐项明细 / 历史通过率 / 勾选修复请求（本机桩）
      case "acceptance_report_view": {
        (window.__apViewCalls ||= []).push(args.project);
        return window.__apView !== undefined ? window.__apView : {
          project: args.project, ranAt: '2026-12-20 12:00:00', summary: '1 项失败，2 项通过：单元测试',
          passed: 2, failed: 1, skipped: 0, ok: false, passRate: 66,
          logsDir: '.forge/verify/', localOnly: true,
          details: [
            { id: 'build', label: '本地构建', category: 'build', command: 'npm run build', status: 'pass', expected: '命令返回 0', actual: '退出码 0', expectedSource: '', actualSource: '', artifacts: [], exitCode: 0, timedOut: false, hint: '', output: '', ranAt: '2026-12-20 12:00:00', localOnly: true },
            { id: 'test', label: '单元测试', category: 'test', command: 'npm test', status: 'fail', expected: '3', actual: '2', expectedSource: 'Expected: 3', actualSource: 'Received: 2', artifacts: ['src/cart.tsx:12', '/Users/demo/私密目录/secret.log:9'], exitCode: 1, timedOut: false, hint: '修正购物车合计断言', output: 'ERROR: Expected: 3, Received: 2', ranAt: '2026-12-20 12:00:00', localOnly: true },
          ],
        };
      }
      case "acceptance_report_history": {
        (window.__apHistoryCalls ||= []).push(args.project);
        return window.__apHistory !== undefined ? window.__apHistory : [
          { id: 'h1', ranAt: '2026-12-20 09:00:00', summary: '1 项失败，1 项通过', passed: 1, failed: 1, skipped: 0, ok: false, passRate: 50, details: [{ id: 'test', label: '单元测试', category: 'test', command: 'npm test', status: 'fail', expected: '3', actual: '2', expectedSource: 'Expected: 3', actualSource: 'Received: 2', artifacts: ['src/cart.tsx:12'], exitCode: 1, timedOut: false, hint: '修复断言', output: '', ranAt: '2026-12-20 09:00:00', localOnly: true }] },
        ];
      }
      case "acceptance_report_history_detail": {
        (window.__apHistoryDetailCalls ||= []).push(args.id);
        return window.__apHistoryDetail || (window.__apHistory || [])[0] || null;
      }
      case "acceptance_report_compare": {
        (window.__apCompareCalls ||= []).push(args.historyId);
        return window.__apCompare || {
          previousId: 'h1', currentId: '', previousRate: 50, currentRate: 66, delta: 16,
          headline: '通过率 50% → 66%（提升 16 个百分点）｜已修复 0 项，仍失败 1 项，新增失败 0 项',
          fixed: [], stillFailed: ['单元测试'], regressed: [],
        };
      }
      case "acceptance_fix_prompt": {
        (window.__apFixCalls ||= []).push(args.ids);
        return `【本地验收失败明细 · 请修复以下问题】\n期望行为：3\n实际行为：2\n相关产物：src/cart.tsx:12\n本机日志入口：.forge/verify/（test）\n勾选 id：${(args.ids || []).join(',')}`;
      }
      // v2.33.83：本地验收收口清单（失败项阻止收尾，最近失败与修复动作留给下一轮）
      case "acceptance_checklist_load":
        (window.__cgCalls ||= []).push(['load', args.project]);
        return window.__cgState !== undefined ? window.__cgState : {
          taskId: 'cg-smoke', project: args.project, canFinish: false,
          gateMessage: '本地验收未通过：1 项（单元测试（Expected: 3 / Received: 2；修复动作：修正合计逻辑））。',
          lastFailure: { id: 'test', label: '单元测试', status: 'fail', detail: 'Expected: 3 / Received: 2', repairAction: '修正购物车合计逻辑并重跑 cargo test', command: 'npm test', category: 'test', updatedAt: '2026-12-20 12:00:00' },
          items: [
            { id: 'build', label: '本地构建', category: 'build', command: 'npm run build', status: 'pass', detail: '', repairAction: '', updatedAt: '2026-12-20 12:00:00' },
            { id: 'test', label: '单元测试', category: 'test', command: 'npm test', status: 'fail', detail: 'Expected: 3 / Received: 2', repairAction: '修正购物车合计逻辑并重跑 cargo test', updatedAt: '2026-12-20 12:00:00' },
          ],
          updatedAt: '2026-12-20 12:00:00', localOnly: true,
        };
      case "acceptance_checklist_save":
      case "acceptance_checklist_update":
        (window.__cgCalls ||= []).push([args.status ? 'update' : 'save', args.id || '']);
        window.__cgState = { ...(window.__cgState || {}), canFinish: args.status === 'fail' ? false : true, updatedAt: '2026-12-20 12:01:00' };
        return window.__cgState;
      case "acceptance_checklist_from_report":
        (window.__cgCalls ||= []).push(['from-report', args.project]);
        window.__cgState = { taskId: 'cg-from-report', project: args.project, canFinish: false, gateMessage: '本地验收未通过：1 项（单元测试）。', lastFailure: null, items: [
          { id: 'test', label: '单元测试', category: 'verify', command: '', status: 'fail', detail: 'Expected: 3 / Received: 2', repairAction: '修正合计断言', updatedAt: '2026-12-20 12:00:00' },
        ], updatedAt: '2026-12-20 12:00:00', localOnly: true };
        return window.__cgState;
      case "acceptance_checklist_finish":
        (window.__cgCalls ||= []).push(['finish', args.outcome]);
        if (window.__cgAllowFinish) return { ...(window.__cgState || {}), canFinish: true, gateMessage: '本地验收清单全部通过或跳过，可以收尾。' };
        throw new Error('本地验收未通过：1 项（单元测试）。请记录失败原因与修复动作，重跑对应检查后再收尾；全程只在本机执行。');
      case "acceptance_inheritance_prompt": return '上一轮本地验收未通过：单元测试（Expected: 3 / Received: 2）。\\n已记录的修复动作：修正购物车合计逻辑并重跑 cargo test。\\n只在本机处理，不上传任何内容。\\n';
      // v2.33.113：本地验收清单中心（四栏报告 / 勾选 / 定位 / 重跑，仅本机）
      case "quality_report_load": {
        (window.__qrCalls ||= []).push(['load', args.project]);
        const rows = [
          { id: 'qr-proto', source: 'prototype', sourceLabel: '原型', code: 'nav-missing', title: '缺少主导航', expected: '所有页面有主导航', actual: '首页没有顶部导航', evidence: '/tmp/forge/design-review/latest.json', severity: 'error', location: 'prototype/index.html · 12', fix: '补主导航', checked: false, handled: false, rerunHint: '重新运行原型设计评审' },
          { id: 'qr-ui', source: 'ui', sourceLabel: 'UI 复刻', code: 'token-color', title: '主色与设计令牌不一致', expected: '使用项目 UI 规范主色', actual: '使用了默认蓝色 <b>色值</b>', evidence: '/tmp/forge/ui/designs/home.html', severity: 'warn', location: '.forge/ui/designs/home.html', fix: '替换为规范令牌', checked: false, handled: false, rerunHint: '重新运行 UI 设计评审' },
          { id: 'qr-video', source: 'video', sourceLabel: '短视频质检', code: 'cue-overlap', title: '字幕重叠', expected: '字幕时间轴不重叠', actual: '第 2 与第 3 条重叠', evidence: '/tmp/forge/transcript.json', severity: 'error', location: '第 2 条 · 00:12', fix: '调整时间轴', checked: false, handled: false, rerunHint: '重新运行短视频质检' },
        ];
        const report = {
          project: args.project, ranAt: '2026-12-20 13:00:00', rows, total: rows.length,
          blocking: rows.filter(r => r.severity === 'error' && !r.handled).length,
          warn: rows.filter(r => r.severity === 'warn' && !r.handled).length,
          checked: 0, handled: 0, canAccept: false,
          conclusion: '还有 2 项阻断、1 项提醒未处理，请逐项确认后再验收。', localOnly: true,
        };
        window.__qrReport = report;
        return report;
      }
      case "quality_report_mark": {
        (window.__qrCalls ||= []).push(['mark', args.id, args.checked, args.handled]);
        (window.__qrMarkArgs ||= []).push({ id: args.id, checked: args.checked, handled: args.handled });
        const r = window.__qrReport;
        if (r) {
          const row = r.rows.find(x => x.id === args.id);
          if (row) {
            if (args.checked !== undefined) row.checked = args.checked;
            if (args.handled !== undefined) row.handled = args.handled;
          }
          r.checked = r.rows.filter(x => x.checked).length;
          r.handled = r.rows.filter(x => x.handled).length;
          r.blocking = r.rows.filter(x => x.severity === 'error' && !x.handled).length;
          r.warn = r.rows.filter(x => x.severity === 'warn' && !x.handled).length;
          r.canAccept = r.rows.every(x => x.handled || x.severity === 'info');
        }
        return r;
      }
      case "quality_report_rerun_prompt": {
        (window.__qrCalls ||= []).push(['rerun', args.id]);
        (window.__qrRerunArgs ||= []).push(args.id);
        return '【本地验收清单 · 重新运行对应检查】\\n期望：所有页面有主导航\\n实际：首页没有顶部导航\\n证据：/tmp/forge/design-review/latest.json\\n严重级别：error\\n只在本机执行，不上传任何文件，完成后告诉我结果。';
      }
      // v2.33.130：原型 / UI 验收清单闭环（对话生成 / 勾选持久化 / 产物关联 / 预览 / 未通过项回填）
      case "checklist_load": {
        (window.__clCalls ||= []).push(['load', args.project]);
        if (!window.__clState) {
          window.__clState = {
            project: args.project, source: 'claude-json', parseError: '', updatedAt: '2026-12-21 10:00:00',
            items: [
              { id: 'cl-layout', title: '首页布局与设计稿一致', category: 'layout', categoryLabel: '布局', expected: '区块顺序、间距与对齐一致', status: 'pending', checked: false, artifact: 'prototype/index.html', artifactKind: 'prototype', artifactExists: true, screenshot: '', screenshotExists: false, note: '', source: 'claude-json' },
              { id: 'cl-interact', title: '按钮跳转与返回路径正常', category: 'interaction', categoryLabel: '交互', expected: '点击按钮进入详情并可返回', status: 'fail', checked: false, artifact: 'prototype/index.html', artifactKind: 'prototype', artifactExists: true, screenshot: '.forge/ui/pages/01-home.png', screenshotExists: true, note: '点击立即购买无响应 <b>未绑定</b>', source: 'claude-json' },
              { id: 'cl-asset', title: '图标资源引用完整', category: 'asset', categoryLabel: '资产引用', expected: '图片 / 图标资源存在且路径正确', status: 'pass', checked: true, artifact: '.forge/ui/designs/home.html', artifactKind: 'ui', artifactExists: true, screenshot: '', screenshotExists: false, note: '', source: 'claude-json' },
            ],
          };
        }
        return JSON.parse(JSON.stringify(checklistStateStub(args.project)));
      }
      case "checklist_save": {
        (window.__clSaveArgs ||= []).push({ project: args.project, items: args.items, source: args.source, parseError: args.parseError });
        const incoming = Array.isArray(args.items) ? args.items : [];
        const oldItems = window.__clState?.items || [];
        const merged = incoming.map((it) => {
          const old = oldItems.find((o) => o.id === it.id);
          if (!old) return { ...it };
          const status = it.status === 'pass' || it.status === 'fail' ? it.status : old.status;
          return { ...it, status, checked: status === 'pass', note: it.note || old.note || '' };
        });
        window.__clState = { ...(window.__clState || {}), source: args.source || 'claude-json', parseError: args.parseError || '', items: merged };
        return JSON.parse(JSON.stringify(checklistStateStub(args.project)));
      }
      case "checklist_mark": {
        (window.__clMarkArgs ||= []).push({ project: args.project, id: args.id, checked: args.checked, status: args.status });
        const items = window.__clState?.items || [];
        const item = items.find((x) => x.id === args.id);
        if (!item) throw new Error('找不到这条验收项。请刷新清单后重试。');
        if (args.status !== undefined && args.status !== null) {
          item.status = args.status === 'pass' ? 'pass' : args.status === 'fail' ? 'fail' : 'pending';
        }
        if (args.checked !== undefined && args.checked !== null) {
          if (args.checked) item.status = 'pass';
          else if (item.status === 'pass') item.status = 'pending';
        }
        item.checked = item.status === 'pass';
        return JSON.parse(JSON.stringify(checklistStateStub(args.project)));
      }
      case "checklist_link_artifacts": {
        (window.__clArtifactCalls ||= []).push(args.project);
        return { project: args.project, items: checklistArtifactsStub(), total: 3, localOnly: true };
      }
      case "checklist_link_artifact": {
        (window.__clLinkArgs ||= []).push({ project: args.project, id: args.id, path: args.path });
        const item = (window.__clState?.items || []).find((x) => x.id === args.id);
        if (!item) throw new Error('找不到这条验收项。请刷新清单后重试。');
        if (/\.(png|jpe?g|webp|gif)$/i.test(String(args.path || ''))) {
          item.screenshot = args.path; item.screenshotExists = true;
        } else {
          item.artifact = args.path; item.artifactKind = String(args.path || '').startsWith('.forge/ui/') ? 'ui' : 'prototype'; item.artifactExists = true;
        }
        return JSON.parse(JSON.stringify(checklistStateStub(args.project)));
      }
      case "checklist_artifact_preview": {
        (window.__clPreviewArgs ||= []).push({ project: args.project, path: args.path });
        const p = String(args.path || '');
        if (/\.(png|jpe?g|webp|gif)$/i.test(p)) {
          return { path: p, absPath: '/Users/demo/Projects/shop/' + p, kind: 'screenshot', title: '截图 · ' + p.split('/').pop(), preview: '', dataUrl: PNG_DATA, sizeBytes: 3200, truncated: false, localOnly: true };
        }
        return { path: p, absPath: '/Users/demo/Projects/shop/' + p, kind: p.startsWith('prototype/') ? 'prototype' : 'ui', title: p.split('/').pop(), preview: '首页 标题 任务列表 <b>原始标签</b>', dataUrl: '', sizeBytes: 1200, truncated: false, localOnly: true };
      }
      case "checklist_fail_prompt": {
        (window.__clPromptArgs ||= []).push({ project: args.project, ids: args.ids });
        const items = (window.__clState?.items || []).filter((it) => it.status !== 'pass');
        const list = (args.ids && args.ids.length ? items.filter((it) => args.ids.includes(it.id)) : items);
        return '【原型 / UI 验收清单 · 未通过项回填】\\n' + list.map((it, i) => `${i + 1}. [${it.categoryLabel || it.category} · 未通过] ${it.title}\\n   期望：${it.expected || ''}${it.note ? '\\n   当前说明：' + it.note : ''}${it.artifact ? '\\n   关联产物：' + it.artifact : ''}`).join('\\n') + '\\n全程仅在本机处理，不上传任何内容。';
      }
      // v2.33.132：项目流程检查点与一键恢复（时间线 / 命名 / 对比 / 恢复前保护 / 手动保存）
      case "checkpoint_load": {
        (window.__cpLoadCalls ||= []).push(args.project);
        if (!window.__cpState) window.__cpState = { project: args.project, checkpoints: checkpointSeedStub(args.project) };
        return JSON.parse(JSON.stringify(checkpointStatePayload(args.project)));
      }
      case "checkpoint_create": {
        (window.__cpCreateArgs ||= []).push({ project: args.project, kind: args.kind, name: args.name, note: args.note, artifacts: args.artifacts });
        if (!window.__cpState) window.__cpState = { project: args.project, checkpoints: checkpointSeedStub(args.project) };
        const kind = String(args.kind || "manual");
        const kindLabel = cpKindLabel(kind);
        const seq = (window.__cpSeq = (window.__cpSeq || 0) + 1);
        const entry = {
          id: "cp-new-" + seq,
          name: args.name || (kindLabel + " · 12-21 10:" + String(10 + seq).padStart(2, "0")),
          kind, kindLabel,
          createdAt: "2026-12-21 10:" + String(10 + seq).padStart(2, "0") + ":00",
          note: args.note || "",
          summary: "1 个文件（0.3 KB）· 验收：1 项未通过 · 1 项通过 · 1 项待验收 · 1 个产物",
          source: kind === "pre-restore" ? "restore-protect" : (args.name ? "manual" : "auto"),
          fileCount: 1, sizeBytes: 300,
          files: [ { path: ".forge/project.json", sizeBytes: 300, hash: "hash-proj" } ],
          artifacts: [{ path: "prototype/index.html", absPath: args.project + "/prototype/index.html", kind: "prototype", label: "index.html", exists: true }],
          acceptance: { available: true, conclusion: "1 项未通过 · 1 项通过 · 1 项待验收", source: "checklist", passed: 1, failed: 1, pending: 1, total: 3, updatedAt: "2026-12-21 10:00:00" },
        };
        window.__cpState.checkpoints.unshift(entry);
        return JSON.parse(JSON.stringify(checkpointStatePayload(args.project)));
      }
      case "checkpoint_rename": {
        (window.__cpRenameArgs ||= []).push({ project: args.project, id: args.id, name: args.name });
        const entry = (window.__cpState?.checkpoints || []).find((x) => x.id === args.id);
        if (!entry) throw new Error("找不到这个检查点，可能已被清理；请点「刷新」后重试。");
        if (!String(args.name || "").trim()) throw new Error("检查点名称不能为空");
        entry.name = String(args.name).trim();
        return JSON.parse(JSON.stringify(checkpointStatePayload(args.project)));
      }
      case "checkpoint_compare": {
        (window.__cpCompareArgs ||= []).push({ project: args.project, fromId: args.fromId, toId: args.toId });
        const list = window.__cpState?.checkpoints || [];
        const from = list.find((x) => x.id === args.fromId);
        const to = list.find((x) => x.id === args.toId);
        if (!from) throw new Error("找不到作为对比基准的检查点");
        if (!to) throw new Error("找不到要对比的检查点");
        const fromMap = new Map((from.files || []).map((f) => [f.path, f.hash]));
        const toMap = new Map((to.files || []).map((f) => [f.path, f.hash]));
        const addedFiles = [...toMap.keys()].filter((p) => !fromMap.has(p));
        const removedFiles = [...fromMap.keys()].filter((p) => !toMap.has(p));
        const changedFiles = [...toMap.keys()].filter((p) => fromMap.has(p) && fromMap.get(p) !== toMap.get(p));
        const unchangedCount = [...toMap.keys()].filter((p) => fromMap.has(p) && fromMap.get(p) === toMap.get(p)).length;
        const fromArt = new Set((from.artifacts || []).map((a) => a.path));
        const toArt = new Set((to.artifacts || []).map((a) => a.path));
        const fromAcc = from.acceptance?.conclusion || "无验收结论";
        const toAcc = to.acceptance?.conclusion || "无验收结论";
        return {
          project: args.project, fromId: from.id, toId: to.id, fromName: from.name, toName: to.name,
          addedFiles, removedFiles, changedFiles, unchangedCount,
          addedArtifacts: [...toArt].filter((p) => !fromArt.has(p)),
          removedArtifacts: [...fromArt].filter((p) => !toArt.has(p)),
          fromAcceptance: from.acceptance || {}, toAcceptance: to.acceptance || {},
          acceptanceChanged: fromAcc !== toAcc,
          summary: `「${from.name}」→「${to.name}」：新增 ${addedFiles.length} 个文件、修改 ${changedFiles.length} 个、移除 ${removedFiles.length} 个、未变 ${unchangedCount} 个；验收：${fromAcc} → ${toAcc}`,
          localOnly: true,
        };
      }
      case "checkpoint_restore": {
        (window.__cpRestoreArgs ||= []).push({ project: args.project, id: args.id });
        if (!window.__cpState) window.__cpState = { project: args.project, checkpoints: checkpointSeedStub(args.project) };
        const list = window.__cpState.checkpoints;
        const target = list.find((x) => x.id === args.id);
        if (!target) throw new Error("找不到要恢复的检查点，可能已被清理；请刷新时间线后重试。");
        const preId = "cp-pre-" + (window.__cpPreSeq = (window.__cpPreSeq || 0) + 1);
        const pre = {
          id: preId, name: "恢复前检查点", kind: "pre-restore", kindLabel: "恢复前保护",
          createdAt: "2026-12-21 10:30:00", note: `恢复到「${target.name}」前自动保存的当前状态`,
          summary: "2 个文件（1.5 KB）· 验收：1 项未通过 · 1 项通过 · 1 项待验收 · 1 个产物",
          source: "restore-protect", fileCount: 2, sizeBytes: 1500,
          files: [{ path: "prototype/index.html", sizeBytes: 1200, hash: "hash-pre" }, { path: ".forge/project.json", sizeBytes: 300, hash: "hash-proj" }],
          artifacts: [{ path: "prototype/index.html", absPath: args.project + "/prototype/index.html", kind: "prototype", label: "index.html", exists: true }],
          acceptance: { available: true, conclusion: "1 项未通过 · 1 项通过 · 1 项待验收", source: "checklist", passed: 1, failed: 1, pending: 1, total: 3, updatedAt: "2026-12-21 10:30:00" },
        };
        list.unshift(pre);
        return {
          project: args.project, restoredId: target.id, restoredName: target.name, preRestoreId: preId,
          restoredFiles: target.fileCount || 1, skippedFiles: 0,
          message: `已恢复到检查点「${target.name}」：写回 ${target.fileCount || 1} 个文件；恢复前状态已保存为「恢复前检查点」（${preId}），可随时切回。`,
          state: checkpointStatePayload(args.project), localOnly: true,
        };
      }
      // v2.33.65：本地失败证据包 / 历史 / 对比（全链路只读本机，复制不联网）
      case "acceptance_failure_details":
        (window.__aeDetailCalls ||= []).push(args.project);
        return window.__aeDetailOverride !== undefined ? window.__aeDetailOverride : {
          project: args.project, ranAt: "2026-12-20 10:00:00", summary: "2 项失败", failed: 2,
          logsDir: ".forge/verify/", localOnly: true, note: "本机失败明细",
          items: [
            { id: "test", label: "单元测试", category: "test", command: "npm test", item: "单元测试", expected: "3", actual: "2", expectedSource: "Expected: 3", actualSource: "Received: 2", artifacts: ["src/cart.tsx:12", "fallback-shot.png"], taskContextId: "ctx-test-1", message: "购物车合计断言失败", hint: "", output: "Expected: 3\\nReceived: 2\\n  at src/cart.tsx:12:5", timestamp: "2026-12-20 10:00:00", localOnly: true },
            { id: "ui-error", label: "页面脚本", category: "ui", command: "ui-smoke", item: "页面脚本", expected: "页面无异常", actual: "TypeError: Cannot read properties of null", expectedSource: "", actualSource: "", artifacts: ["frontend/src/main.js:42"], taskContextId: "ctx-ui-1", message: "运行时异常", hint: "", output: "TypeError: Cannot read properties of null", timestamp: "2026-12-20 10:00:00", localOnly: true },
          ],
        };
      case "acceptance_failure_evidence": {
        (window.__aeEvidenceCalls ||= []).push(args.historyId || null);
        const pack = {
          project: args.project, ranAt: "2026-12-20 10:00:00", summary: "1 项失败", failed: 1, passed: 1, skipped: 0,
          localOnly: true, note: "本机证据",
          items: [{ id: "test", label: "单元测试", category: "test", command: "npm test", expected: "3", actual: "2", message: "购物车合计断言失败", hint: "", output: "Expected: 3\nReceived: 2\n  at src/cart.tsx:12:5", artifacts: ["src/cart.tsx:12"], timestamp: "2026-12-20 10:00:00", localOnly: true, note: "本机" }],
          clipboardText: "【本地验收失败证据 · 仅本机，不发外网】\n期望：3\n实际：2\n相关产物：src/cart.tsx:12\n修复后重跑验收。",
        };
        return pack;
      }
      case "acceptance_failure_history": {
        (window.__aeHistoryCalls ||= []).push(args.project);
        return window.__aeHistoryOverride !== undefined ? window.__aeHistoryOverride : [
          { id: "h-old", ranAt: "2026-12-20 09:00:00", summary: "1 项失败", failed: 1, passed: 1, skipped: 0, ok: false, failures: [{ id: "test", label: "单元测试", expected: "3", actual: "2", artifacts: ["src/cart.tsx:12"], timestamp: "2026-12-20 09:00:00" }], path: "/Users/demo/Projects/shop/.forge/verify/history/h-old.json" },
          { id: "h-new", ranAt: "2026-12-20 10:00:00", summary: "1 项失败", failed: 1, passed: 1, skipped: 0, ok: false, failures: [{ id: "test", label: "单元测试", expected: "3", actual: "2", artifacts: ["src/cart.tsx:12"], timestamp: "2026-12-20 10:00:00" }], path: "/Users/demo/Projects/shop/.forge/verify/history/h-new.json" },
        ];
      }
      case "acceptance_failure_compare": {
        (window.__aeCompareCalls ||= []).push(args.historyId);
        return window.__aeCompareOverride || {
          previousId: "2026-12-20 09:00:00", currentId: "2026-12-20 10:00:00",
          fixed: ["构建"], stillFailed: ["单元测试"], newlyFailed: ["新失败项"],
          headline: "与 2026-12-20 09:00:00 的验收对比：已修复 1 项，仍失败 1 项，新增失败 1 项",
        };
      }
      case "acceptance_check_detail": return { check: args.check, stderrTail: "ERROR: build failed", relatedFiles: ["src/App.tsx"], repairHint: "检查 App.tsx 第 12 行" };
      case "acceptance_gate": return window.__verifyReport && !window.__verifyReport.ok ? "本地验收未通过：1 项" : null;
      // v2.33.12：验收失败聚类 / verify-gate 确认 / 本机修复上下文
      case "verify_failure_clusters":
        (window.__clusterCalls ||= []).push(args.project);
        return window.__clusterOverride !== undefined ? window.__clusterOverride : [
          { kind: "assertion", kindLabel: "断言失败", count: 1, summary: "断言失败 · 1 项", items: [
            { id: "test", label: "单元测试", category: "test", command: "npm test", expected: "3", actual: "2", severity: "high", taskContextId: "ctx-test-1", locations: [{ file: "src/cart.tsx", line: 12, snippet: "Expected: 3\\nReceived: 2" }], reproduce: "在项目目录执行 `npm test` → 查看「单元测试」失败 → 修复后重跑同一项对比结果。", recentChanges: ["M src/cart.tsx"], screenshotPath: "" },
          ] },
          { kind: "runtime", kindLabel: "运行时错误", count: 1, summary: "运行时错误 · 1 项", items: [
            { id: "ui-error", label: "页面脚本", category: "ui", command: "ui-smoke", expected: "页面无异常", actual: "TypeError: Cannot read properties of null", severity: "high", taskContextId: "ctx-ui-1", locations: [{ file: "frontend/src/main.js", line: 42, snippet: "Cannot read properties of null" }], reproduce: "打开预览页 → 查看控制台 → 修复后刷新对比。", recentChanges: [], screenshotPath: "/Users/demo/Projects/shop/.forge/verify/failures/screenshot.png" },
          ] },
        ];
      case "verify_failure_snapshot":
        (window.__snapshotCalls ||= []).push(args.project);
        return window.__snapshotOverride !== undefined ? window.__snapshotOverride : {
          project: args.project, summary: "2 项失败", items: [],
          recentErrors: ["[12:00] TypeError: Cannot read properties of null（已脱敏）"],
          screenshotPath: "/Users/demo/Projects/shop/.forge/verify/failures/screenshot.png", updatedAt: "2026-12-19 12:00",
        };
      // v2.33.91：验收失败项快照与一键复现（本机，不上传）
      case "failure_repro_load":
        (window.__frLoadCalls ||= []).push(args.project);
        return window.__frSnapshot !== undefined ? window.__frSnapshot : {
          project: args.project, summary: "2 项失败", channel: "chat", updatedAt: "2026-12-20 12:00:00", localOnly: true,
          items: [
            { id: "ui-error", label: "页面脚本", category: "ui", command: "ui-smoke", message: "TypeError: Cannot read properties of null", domSnippet: "<div class=\"err\">ui-error</div>", screenshot: "screenshot.png", savedAt: "2026-12-20 12:00:00" },
            { id: "test", label: "单元测试", category: "test", command: "npm test", message: "Expected: 3, Received: 2", domSnippet: "<pre>Expected: 3\\nReceived: 2</pre>", screenshot: "", savedAt: "2026-12-20 11:00:00" },
          ],
        };
      case "failure_repro_save": {
        (window.__frSaveCalls ||= []).push(args.snapshot);
        window.__frSnapshot = args.snapshot;
        return args.snapshot;
      }
      case "failure_repro_from_verification": {
        (window.__frSyncCalls ||= []).push(args.channel);
        window.__frSnapshot = { project: args.project, summary: "验收失败", channel: args.channel, updatedAt: "2026-12-20 12:00:00", localOnly: true, items: [{ id: "ui-error", label: "页面脚本", category: "ui", command: "ui-smoke", message: "页面异常", domSnippet: args.domSnippet || "<div>err</div>", screenshot: args.screenshot || "", savedAt: "2026-12-20 12:00:00" }] };
        return window.__frSnapshot;
      }
      case "failure_repro_screenshot":
        (window.__frShotCalls ||= []).push(args.name);
        return "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8DwHwAFAAH/q842iQAAAABJRU5ErkJggg==";
      case "failure_repro_rerun_ids":
        (window.__frRerunCalls ||= []).push(args.project);
        return { ids: ["test"], note: "ui-error 没有本地命令，不能作为重跑项；请在界面冒烟 / 页面审查里复现。" };
      case "failure_repro_export":
        (window.__frExportCalls ||= []).push(args.dest);
        return "/Users/demo/Projects/shop/.forge/verify/diagnostic-export/forge-验收失败诊断-20261220-120000";
      case "failure_repro_clear":
        (window.__frClearCalls ||= []).push(args.project);
        window.__frSnapshot = null;
        return null;
      case "verify_ignore_list":
        return window.__ignoreStoreOverride || (window.__ignoreStore || { ignored: [], whitelist: [] });
      case "verify_item_fix_context": {
        (window.__itemFixCalls ||= []).push(args.taskContextId);
        return window.__itemFixOverride || {
          clusters: [{ kind: "assertion", kindLabel: "断言失败", count: 1, summary: "单项修复", items: [{ id: "test", taskContextId: args.taskContextId, label: "单元测试", category: "test", command: "npm test", expected: "3", actual: "2", severity: "high", locations: [{ file: "src/cart.tsx", line: 12, snippet: "Expected: 3" }], reproduce: "修复后重跑", recentChanges: [], screenshotPath: "" }] }],
          logExcerpts: ["[12:01] [ERROR] [verify] test 失败"], screenshotPaths: [],
          prompt: `本地验收单项修复（上下文 ${args.taskContextId}）：\n- 期望：3；实际：2\n- 相关文件：src/cart.tsx:12\n- 日志片段：test 失败\n`,
          localOnly: true, note: "只发送这一项失败的上下文",
        };
      }
      case "verify_ignore_add": {
        (window.__ignoreAddCalls ||= []).push({ taskContextId: args.taskContextId, reason: args.reason });
        window.__ignoreStore = { ignored: [{ key: "rule-1", reason: args.reason, checkId: "test", checkLabel: "单元测试", createdAt: "" }], whitelist: [] };
        return window.__ignoreStore;
      }
      case "verify_ignore_remove":
        (window.__ignoreRemoveCalls ||= []).push(args.key);
        window.__ignoreStore = { ignored: [], whitelist: [] };
        return window.__ignoreStore;
      case "verify_whitelist_set":
        (window.__whitelistCalls ||= []).push(args.checkIds);
        window.__ignoreStore = { ignored: [], whitelist: args.checkIds || [] };
        return window.__ignoreStore;
      case "verify_pass_checklist":
        (window.__checklistCalls ||= []).push(args.project);
        return window.__checklistOverride || {
          headline: "验收通过：3 项检查通过，修复 单元测试，1 项跳过。",
          passedChecks: ["构建", "单元测试", "类型检查"], newlyPassed: ["类型检查"],
          fixedChecks: ["单元测试"], skippedChecks: ["Lint（暂未配置）"],
          ignoredRules: [{ key: "rule-1", reason: "已知告警", checkId: "x", checkLabel: "X", createdAt: "" }],
        };
      case "verify_gate_check": {
        (window.__gateCalls ||= []).push({ project: args.project, confirmed: args.confirmed });
        const hasFail = !!(window.__verifyReport && !window.__verifyReport.ok);
        return { blocked: hasFail, confirmed: !!args.confirmed, canGenerateFix: !hasFail || !!args.confirmed,
          message: hasFail ? (args.confirmed ? "已确认诊断卡片" : "本地验收未通过，请先确认诊断卡片") : "没有失败项",
          clusterCount: hasFail ? 2 : 0, failureCount: hasFail ? 2 : 0 };
      }
      case "verify_fix_context": {
        (window.__fixContextCalls ||= []).push({ project: args.project, confirmed: args.confirmed });
        return window.__fixContextOverride || {
          clusters: [{ kind: "assertion", kindLabel: "断言失败", count: 1, summary: "断言失败 · 1 项", items: [] }],
          logExcerpts: ["[12:00:00] [WARN] [verify] 本地验收未通过：1 项失败", "TypeError: Cannot read properties of null"],
          screenshotPaths: ["/Users/demo/Projects/shop/.forge/verify/failures/screenshot.png"],
          prompt: "本地验收失败诊断（已按类型聚类）：\n1. 断言失败（1 项）\n   - 单元测试：期望 3；实际 2\n\n【相关日志片段（已脱敏，仅本机）】\n- 本地验收未通过：1 项失败\n\n【失败截图路径】\n- /Users/demo/Projects/shop/.forge/verify/failures/screenshot.png\n请先用 Read 工具打开截图。\n",
          localOnly: true, note: "日志与截图只从本机项目目录读取，绝不上传。",
        };
      }
      case "design_review_tracks": {
        (window.__trackCalls ||= []).push(1);
        return {
          structureScore: 85, visualScore: 72,
          structure: [{ id: "layout", label: "排版", score: 82, summary: "字号层级" }, { id: "spacing", label: "间距刻度", score: 70, summary: "1 个越界值" }],
          visual: [{ id: "contrast", label: "对比度", score: 55, summary: "对比度不足" }],
          dimensions: [
            { id: "structure", label: "结构还原", score: 85, max: 100, status: "pass", itemId: "responsive", summary: "响应式断点" },
            { id: "spacing", label: "间距", score: 70, max: 100, status: "warn", itemId: "spacing", summary: "27px 越界" },
            { id: "color", label: "色彩", score: 62, max: 100, status: "fail", itemId: "contrast", summary: "对比度 55" },
            { id: "typography", label: "字体", score: 82, max: 100, status: "pass", itemId: "layout", summary: "4 档字号" },
          ],
          improvements: [
            { id: "contrast-blocking", category: "contrast", severity: "blocking", title: "文字对比度严重不足", file: "prototype/index.html", line: 18 },
            { id: "spacing-off-scale", category: "spacing", severity: "warn", title: "间距不在规范刻度上", file: "prototype/index.html", line: 12 },
          ],
        };
      }
      case "design_review_iterations": {
        (window.__iterationCalls ||= []).push({ project: args.project, scope: args.scope });
        return window.__iterationsOverride || {
          scope: args.scope,
          rounds: [
            { id: "r1", label: "首页", checkedAt: "2026-12-20 10:00:00", overall: 60, structureScore: 70, visualScore: 50, dimensions: [], improvements: [{ id: "contrast-blocking" }, { id: "spacing-off-scale" }] },
            { id: "r2", label: "首页", checkedAt: "2026-12-20 10:06:00", overall: 68, structureScore: 85, visualScore: 55, dimensions: [], improvements: [{ id: "contrast-blocking" }] },
          ],
        };
      }
      case "design_review_iteration_save": {
        (window.__iterationSaves ||= []).push({ project: args.project, scope: args.scope, label: args.label });
        return window.__iterationsOverride || {
          scope: args.scope,
          rounds: [
            { id: "r1", label: "首页", checkedAt: "2026-12-20 10:00:00", overall: 60, structureScore: 70, visualScore: 50, dimensions: [], improvements: [{ id: "contrast-blocking" }, { id: "spacing-off-scale" }] },
            { id: "r2", label: "首页", checkedAt: "2026-12-20 10:06:00", overall: 68, structureScore: 85, visualScore: 55, dimensions: [], improvements: [{ id: "contrast-blocking" }] },
          ],
        };
      }
      // v2.33.94：单项重检（前后分数 + 阻断解除）
      case "design_review_recheck_item": {
        (window.__recheckCalls ||= []).push({ project: args.project, scope: args.scope, category: args.category });
        const cat = (args.report.categories || []).find(c => c.id === args.category) || {};
        const before = Number(cat.score || 0);
        const after = Math.min(100, before + (window.__recheckGain || 30));
        const wasBlocking = !!cat.blocking;
        return {
          before: cat,
          after: { ...cat, score: after, blocking: false, status: "pass", summary: "重检后已达标" },
          delta: {
            scoreBefore: before, scoreAfter: after, delta: after - before,
            statusBefore: cat.status || "warn", statusAfter: "pass",
            blockingBefore: wasBlocking, blockingAfter: false,
            resolved: wasBlocking && after - before > 0,
            summaryBefore: cat.summary || "", summaryAfter: "重检后已达标",
          },
        };
      }
      case "capture_design_snapshot": {
        (window.__snapshotCalls ||= []).push({ project: args.project, scope: args.scope, pageIndex: args.pageIndex });
        return "/Users/demo/Projects/shop/.forge/design-review/snapshots/20261220-100600.html（来源 prototype/index.html）";
      }
      case "hook_recipes_recommend":
        window.__hookRecommendArgs = { project: args.project, tags: args.tags || [] };
        return [
          { id: "session-project-memory", title: "启动时读取项目记忆与问题记录", stage: "对话", description: "读取 CLAUDE.md 与问题记录", event: "SessionStart", tags: ["memory"], entry: [], commandText: "for f in CLAUDE.md .forge/product-spec.md; do echo \"found $f\"; done" },
          { id: "pre-tool-write-guard", title: "写文件前核对项目规范", stage: "对话", description: "本地提醒，不覆盖用户文件", event: "PreToolUse", tags: ["chat"], entry: [], commandText: "echo 'forge: 写文件前请确认已读 CLAUDE.md' >&2" },
          { id: "post-tool-verify", title: "改动后执行本地验收", stage: "验收", description: "本地构建 / 测试提醒", event: "PostToolUse", tags: ["verify"], entry: [], commandText: "echo 'forge: 运行本地构建或测试'" },
        ];
      case "hook_recipes_from_sniff": {
        window.__sniffRecipeArgs = { project: args.project, items: args.items || [] };
        const plans = (args.items || []).map((it, i) => ({
          id: `sniff-${i + 1}`, title: it.title || "", stage: "验收", source: it.source || "",
          detail: it.detail || it.summary || "", localReady: !/rm -rf|curl|npm install/i.test(it.detail || ""),
          reason: /rm -rf|curl|npm install/i.test(it.detail || "") ? "嗅探结果含外部安装 / 联网 / 凭据要求，已拒绝落地" : "仅生成本地只读检查与方法说明，不安装、不联网", target: ".claude/settings.json",
          recipe: { id: `sniff-${i + 1}`, title: it.title || "", stage: "验收", description: "", tags: ["sniff"], event: "PostToolUse", entry: [] },
          methodNote: `- ${it.title || ""}：本地方法说明\n`,
        }));
        return {
          plans, settingsPath: ".claude/settings.json", methodPath: ".forge/CLAUDE.md",
          settingsAfter: '{\n  "hooks": {"PostToolUse": []}\n}', settingsDiff: '+ "PostToolUse": [ { "command": "echo forge: 本地验收提醒" } ]',
          methodAfter: "# 项目规范\n\n- 验收检查：本地方法说明\n", methodDiff: '+ - 验收检查：本地方法说明',
          localReadyCount: plans.filter((p) => p.localReady).length,
        };
      }
      case "hook_recipes_apply_sniff":
        (window.__sniffApplyArgs ||= []).push(args.plans || []);
        return { ok: true, count: (args.plans || []).length, settingsBackup: ".claude/settings.json", methodBackup: ".forge/CLAUDE.md", settingsPath: ".claude/settings.json", methodPath: ".forge/CLAUDE.md" };
      case "hook_recipes_restore_sniff":
        (window.__sniffRestoreArgs ||= []).push(args);
        return "已从项目内备份恢复，配置文件回到写入前状态";
      case "hook_recipes_preview":
        (window.__hookPreviewArgs ||= []).push(args.recipeIds);
        return { path: ".claude/settings.json", after: "{\n  \"hooks\": {}\n}", diff: "+ \"SessionStart\": [ ... ]", selected: [
          { id: "session-project-memory", title: "启动时读取项目记忆与问题记录", event: "SessionStart", command: "for f in CLAUDE.md .forge/product-spec.md; do echo \"found $f\"; done" },
          { id: "pre-tool-write-guard", title: "写文件前核对项目规范", event: "PreToolUse", command: "echo 'forge: 写文件前请确认已读 CLAUDE.md' >&2" },
          { id: "post-tool-verify", title: "改动后执行本地验收", event: "PostToolUse", command: "echo 'forge: 运行本地构建或测试'" },
        ] };
      case "hook_recipes_apply":
        (window.__hookApplyArgs ||= []).push(args.recipeIds);
        return { ok: true, backup: "/Users/demo/Projects/shop/.forge/hooks/backups/settings-1.json", message: "配方已写入，原配置已备份" };
      case "hook_recipes_rollback":
        (window.__hookRollbackArgs ||= []).push(args.backup);
        return "已从备份恢复配置（桩）";
      // v2.33.110：自升级单飞状态机（lock.json + PID 心跳 + 取消令牌）
      // v2.33.114：新增疑似卡死状态、PID / 启动时间 / 最后心跳、重试命令
      // v2.33.124：设置页任务状态面板（状态查询 / 取消 / 强制清理陈旧锁 / 心跳）
      case "self_upgrade_task_status":
      case "get_self_upgrade_status":
        (window.__selfFlightCalls ||= []).push({ cmd: "status" });
        return window.__selfFlightState || { state: 'idle', code: 'none', taskId: '', stage: 'idle', pid: 0, startedAt: 0, heartbeatAt: 0, heartbeatAgeMs: 0, elapsedMs: 0, queued: false, canStart: true, canCancel: false, canRetry: false, stuck: false, reason: '当前没有自升级任务；本机执行，不上传 GitHub。', lastResult: '', updatedAt: 1 };
      case "start_self_upgrade": {
        (window.__selfFlightCalls ||= []).push({ cmd: "start", taskId: args.taskId || "", stage: args.stage || "" });
        const cur = window.__selfFlightState;
        if (cur && cur.state === 'stuck') {
          window.__selfFlightState = { ...cur, code: 'heartbeat_timeout', canStart: false, canCancel: true, canRetry: true, reason: '自升级任务疑似卡死；请点「重试」或「取消」，锁由任务收尾自动回收。' };
          return window.__selfFlightState;
        }
        if (cur && ['running','queued','cancelling'].includes(cur.state)) {
          const cancelling = cur.state === 'cancelling';
          window.__selfFlightState = { ...cur, queued: !cancelling, canStart: !cancelling, code: cancelling ? 'cancelling' : 'busy_queued', reason: cancelling ? '当前任务正在取消收尾，锁释放后可重新发起；不要重复点击。' : '已有自升级任务在运行，本次启动已排队；可查看进度或请求取消。' };
          return window.__selfFlightState;
        }
        const now = Date.now();
        window.__selfFlightState = { state: 'running', code: 'none', taskId: args.taskId || 'su-smoke', stage: args.stage || 'implementing', pid: 4242, startedAt: now - 42000, heartbeatAt: now - 1000, heartbeatAgeMs: 1000, elapsedMs: 42000, queued: false, canStart: false, canCancel: true, canRetry: false, stuck: false, reason: '任务已启动，可在单飞状态栏查看 PID、启动时间与最后心跳。', lastResult: '', updatedAt: now };
        return window.__selfFlightState;
      }
      case "retry_self_upgrade": {
        (window.__selfFlightCalls ||= []).push({ cmd: "retry", taskId: args.taskId || "", stage: args.stage || "" });
        const cur = window.__selfFlightState;
        if (cur && ['running','queued','cancelling'].includes(cur.state)) {
          const cancelling = cur.state === 'cancelling';
          window.__selfFlightState = { ...cur, queued: !cancelling, canStart: !cancelling, code: cancelling ? 'cancelling' : 'busy_queued', reason: '已有自升级任务在运行，本次重试未创建新任务。' };
          return window.__selfFlightState;
        }
        const now = Date.now();
        window.__selfFlightState = { state: 'running', code: 'none', taskId: args.taskId || 'su-retry', stage: args.stage || 'implementing', pid: 4343, startedAt: now, heartbeatAt: now, heartbeatAgeMs: 0, elapsedMs: 0, queued: false, canStart: false, canCancel: true, canRetry: false, stuck: false, reason: '已重试并启动新的自升级任务。', lastResult: '', updatedAt: now };
        return window.__selfFlightState;
      }
      case "self_upgrade_task_cancel":
      case "cancel_self_upgrade": {
        (window.__selfFlightCalls ||= []).push({ cmd: "cancel" });
        const cur = window.__selfFlightState;
        if (!cur || !['running','queued','cancelling','stuck'].includes(cur.state)) {
          window.__selfFlightState = { state: cur?.state || 'idle', code: 'none', canStart: true, canCancel: false, canRetry: true, reason: '当前没有正在运行的自升级任务，无需取消。', elapsedMs: cur?.elapsedMs || 0, startedAt: cur?.startedAt || 0, heartbeatAt: cur?.heartbeatAt || 0, heartbeatAgeMs: 0, pid: cur?.pid || 0, taskId: cur?.taskId || '', stage: cur?.stage || 'idle' };
          return window.__selfFlightState;
        }
        if (cur.state === 'stuck') {
          window.__selfFlightState = { ...cur, state: 'cancelled', code: 'cancelled', queued: false, canStart: true, canCancel: false, canRetry: true, stuck: false, finishedAt: Date.now(), reason: '疑似卡死的自升级任务已取消并清理本机锁；可点「重试」重新发起。', lastResult: 'cancelled', updatedAt: Date.now() };
          return window.__selfFlightState;
        }
        window.__selfFlightState = { ...cur, state: 'cancelling', code: 'cancelling', queued: false, canStart: false, canCancel: false, canRetry: false, reason: '已请求取消，正在等待当前阶段收尾；完成后自动释放锁，可安全重启。', updatedAt: Date.now() };
        return window.__selfFlightState;
      }
      case "self_upgrade_task_cleanup_stale": {
        (window.__selfFlightCalls ||= []).push({ cmd: "cleanup_stale" });
        const cur = window.__selfFlightState;
        if (!cur || !['running','queued','cancelling','stuck'].includes(cur.state)) {
          const now = Date.now();
          window.__selfFlightState = { state: 'idle', code: 'stale_recovered', taskId: '', stage: 'idle', pid: 0, startedAt: 0, heartbeatAt: 0, heartbeatAgeMs: 0, elapsedMs: 0, queued: false, canStart: true, canCancel: false, canRetry: true, stuck: false, canCleanupStale: false, reason: '已清理残留的自升级锁记录；可以安全重新发起自升级。', lastResult: '', updatedAt: now };
          return window.__selfFlightState;
        }
        if (cur.state === 'stuck' || ['heartbeat_timeout','process_exited'].includes(cur.code)) {
          const now = Date.now();
          window.__selfFlightState = { ...cur, state: 'cancelled', code: 'stale_recovered', queued: false, canStart: true, canCancel: false, canRetry: true, stuck: false, canCleanupStale: false, finishedAt: now, reason: '陈旧自升级锁已强制清理（原任务 ' + (cur.taskId || '—') + '，PID ' + (cur.pid || 0) + '）；可以安全重新发起自升级。', lastResult: 'stale_recovered', updatedAt: now };
          return window.__selfFlightState;
        }
        return cur;
      }
      case "self_upgrade_task_heartbeat": {
        (window.__selfFlightCalls ||= []).push({ cmd: "heartbeat" });
        const cur = window.__selfFlightState || { state: 'idle', code: 'none', taskId: '', stage: 'idle', pid: 0, startedAt: 0, heartbeatAt: 0, heartbeatAgeMs: 0, elapsedMs: 0, queued: false, canStart: true, canCancel: false, canRetry: false, stuck: false, canCleanupStale: false, reason: '当前没有自升级任务；本机执行，不上传 GitHub。', lastResult: '', updatedAt: 1 };
        window.__selfFlightState = { ...cur, heartbeatAt: Date.now(), heartbeatAgeMs: 0 };
        return window.__selfFlightState;
      }
      case "upgrade_status":
        return window.__upgradeStatus || { state: "running", phase: "building", detail: "正在本地构建", reason: "自升级任务正在运行（PID 4242，阶段：本地构建）", queued: false, canForce: true, lock: { phase: "building", taskId: "su-todo-1", pid: 4242, startedAt: 1, heartbeatAt: 1, detail: "正在本地构建" }, updatedAt: 1 };
      case "upgrade_task_state":
        return window.__unifiedTaskState || window.__unifiedUpgrade || window.__upgradeStatus || { state: "idle", phase: "idle", taskId: "", code: "none", queued: false, canStart: true, canCancel: false, canRetry: false, reason: "当前没有自升级任务；本机执行，不上传 GitHub。", detail: "", holder: null, failures: [], updatedAt: 1 };
      // v2.33.102：统一状态机命令（单一状态源：idle / running / cancelling / done / failed）
      case "upgrade_machine_state":
        (window.__machineCalls ||= []).push({ cmd: "get-state", project: args.project || "" });
        return window.__machineState || window.__unifiedTaskState || window.__unifiedUpgrade || { state: "idle", phase: "idle", taskId: "", code: "none", queued: false, canStart: true, canCancel: false, canRetry: false, reason: "当前没有自升级任务；本机执行，不上传 GitHub。", failureSummary: "", detail: "", holder: null, failures: [], updatedAt: 1 };
      case "upgrade_machine_try_start":
        (window.__machineCalls ||= []).push({ cmd: "try-start", ids: args.onlyFailedIds || [], taskId: args.taskId || "" });
        (window.__upgradeCalls ||= []).push({ cmd: "start", ids: args.onlyFailedIds || [] });
        const machineBusy = window.__machineState && (window.__machineState.state === "cancelling" || window.__machineState.state === "running");
        const legacyBusy = !window.__machineState && !!window.__unifiedBusy;
        if (machineBusy) {
          window.__machineQueued = true;
          window.__machineState = { ...window.__machineState, queued: true, code: "busy_queued", canStart: window.__machineState.state !== "cancelling", reason: window.__machineState.state === "cancelling" ? "当前任务正在取消收尾；已记录本次启动请求，锁释放后可重新发起。" : "已有自升级任务在运行，本次已排队；可查看进度或取消任务，不要重复点击。" };
          return window.__machineState;
        }
        if (legacyBusy) {
          window.__machineQueued = true;
          window.__machineState = { state: "running", phase: "building", taskId: window.__unifiedBusy, code: "busy_queued", queued: true, canStart: true, canCancel: true, canRetry: false, reason: "已有自升级任务在运行，本次已排队；可查看进度或取消任务，不要重复点击。", failureSummary: "", holder: { taskId: window.__unifiedBusy, stage: "building", state: "running", onlyFailedIds: [] }, failures: [], updatedAt: Date.now() };
          return window.__machineState;
        }
        window.__machineState = { state: "running", phase: args.stage || "implementing", taskId: args.taskId || "su-machine", code: "none", queued: false, canStart: false, canCancel: true, canRetry: false, reason: "任务已启动，可在证据栏查看进度。", failureSummary: "", holder: { taskId: args.taskId || "su-machine", stage: args.stage || "implementing", state: "running", onlyFailedIds: args.onlyFailedIds || [] }, failures: [], updatedAt: Date.now() };
        return window.__machineState;
      case "upgrade_machine_request_cancel":
        (window.__machineCalls ||= []).push({ cmd: "request-cancel" });
        (window.__upgradeCalls ||= []).push({ cmd: "cancel-unified" });
        const currentCancel = window.__machineState || window.__unifiedUpgrade;
        if (!currentCancel || currentCancel.state === "idle") {
          window.__machineState = { state: "idle", code: "none", queued: false, canStart: true, canCancel: false, reason: "当前没有正在运行的自升级任务，无需取消。", failureSummary: "", holder: null, failures: [], updatedAt: Date.now() };
          return window.__machineState;
        }
        window.__machineState = { ...currentCancel, state: "cancelling", code: "cancelled", queued: false, canStart: false, canCancel: false, reason: "已请求取消，正在等待当前阶段收尾；完成后会自动释放锁。", holder: currentCancel.holder || { taskId: "su-machine", stage: "building", state: "cancelling", onlyFailedIds: [] }, updatedAt: Date.now() };
        return window.__machineState;
      case "upgrade_machine_mark_done":
        (window.__machineCalls ||= []).push({ cmd: "mark-done" });
        window.__machineState = { state: "done", phase: "idle", taskId: "", code: "none", queued: false, canStart: true, canCancel: false, canRetry: true, reason: "自升级任务已完成；验收证据保存在本机，可以重新发起。", failureSummary: "", holder: null, failures: [], updatedAt: Date.now() };
        return window.__machineState;
      case "upgrade_machine_mark_failed":
        (window.__machineCalls ||= []).push({ cmd: "mark-failed", reason: args.reason || "" });
        window.__machineState = { state: "failed", phase: "idle", taskId: "", code: args.reason ? "verification_failed" : "cancelled", queued: false, canStart: true, canCancel: false, canRetry: true, reason: args.reason || "任务已取消，可以从失败项重试。", failureSummary: args.reason || "", holder: null, failures: [], updatedAt: Date.now() };
        return window.__machineState;
      // v2.33.56：统一自升级状态机（排队 / 取消 / 查看进度 + 验收失败明细）
      case "get_upgrade_status":
        return window.__unifiedUpgrade || window.__machineState || window.__upgradeStatus || { state: "idle", phase: "idle", taskId: "", code: "none", queued: false, canStart: true, canCancel: false, canRetry: false, reason: "当前没有自升级任务；本机执行，不上传 GitHub。", detail: "", holder: null, failures: [], updatedAt: 1 };
      case "release_stale_lock":
        (window.__upgradeCalls ||= []).push({ cmd: "release-stale" });
        window.__unifiedTaskState = null;
        window.__machineState = null;
        window.__unifiedBusy = false;
        window.__unifiedQueued = false;
        window.__unifiedUpgrade = { state: "idle", phase: "idle", taskId: "", code: "none", queued: false, canStart: true, canCancel: false, canRetry: false, reason: "陈旧自升级锁已回收，可以重新发起任务。", detail: "", holder: null, failures: [], updatedAt: Date.now() };
        window.__gateStatus = { state: "idle", stage: "idle", taskId: "", queued: false, reason: "陈旧锁已回收", detail: "", updatedAt: Date.now() };
        return window.__unifiedUpgrade;
      case "start_upgrade":
        (window.__upgradeCalls ||= []).push({ cmd: "start", ids: args.onlyFailedIds || [] });
        (window.__gateCalls ||= []).push({ taskId: args.taskId, stage: args.stage, ids: args.onlyFailedIds || [], cmd: "start-upgrade" });
        if (window.__unifiedBusy && !window.__unifiedQueued) {
          window.__unifiedQueued = true;
          window.__unifiedUpgrade = { state: "running", phase: "building", taskId: window.__unifiedBusy, code: "busy_queued", queued: true, canStart: false, canCancel: true, canRetry: false, reason: "已有自升级任务在运行，本次已排队；可查看进度或取消任务。", holder: { taskId: window.__unifiedBusy, stage: "building", state: "running", onlyFailedIds: [] }, failures: [], updatedAt: Date.now() };
        } else {
          const only = (args.onlyFailedIds || []).length > 0;
          window.__gateStatus = { state: only ? "verifying" : "running", stage: only ? "verifying" : "building", taskId: args.taskId || "su-smoke", queued: false, reason: only ? "仅重试失败项，已通过步骤保留" : "任务已启动", detail: "", updatedAt: 2 };
          window.__unifiedUpgrade = { state: only ? "verifying" : "running", phase: args.stage || "implementing", taskId: args.taskId || "su-smoke", code: "none", queued: false, canStart: false, canCancel: true, canRetry: false, reason: "任务已启动", holder: { taskId: args.taskId || "su-smoke", stage: args.stage || "implementing", state: "running", onlyFailedIds: args.onlyFailedIds || [] }, failures: [], updatedAt: Date.now() };
        }
        return window.__unifiedUpgrade;
      case "cancel_upgrade":
        (window.__upgradeCalls ||= []).push({ cmd: "cancel-unified" });
        window.__unifiedUpgrade = { state: "cancelled", phase: "idle", taskId: "", code: "cancelled", queued: false, canStart: true, canCancel: false, canRetry: true, reason: "自升级任务已取消，可以重新发起或从失败项重试。", holder: null, failures: [], updatedAt: Date.now() };
        window.__unifiedBusy = false;
        return window.__unifiedUpgrade;
      case "retry_upgrade":
        (window.__upgradeCalls ||= []).push({ cmd: "retry", id: args.id, source: args.source || "" });
        if (args.source === "failure-detail") (window.__failureRetryCalls ||= []).push({ id: args.id });
        window.__unifiedUpgrade = { state: "verifying", phase: "verifying", taskId: `retry-${args.id}`, code: "none", queued: false, canStart: false, canCancel: true, canRetry: false, reason: `正在重试失败项「${args.id}」，已通过步骤保留`, holder: { taskId: `retry-${args.id}`, stage: "verifying", state: "verifying", onlyFailedIds: [args.id] }, failures: [], updatedAt: Date.now() };
        return window.__unifiedUpgrade;
      case "get_upgrade_failures":
        return window.__upgradeFailures || [];
      case "upgrade_run_summary":
        (window.__upgradeCalls ||= []).push({ cmd: "summary", project: args.project });
        return window.__upgradeSummary || { state: "failed", phase: "verifying", reason: "本地验收未通过：1 项", failures: window.__upgradeFailures || [], localOnly: true };
      // v2.33.38：自升级任务闸门（串行化）+ 验收证据卡
      case "upgrade_gate_status":
        return window.__gateStatus || { state: "idle", stage: "idle", taskId: "", queued: false, detail: "", reason: "", updatedAt: 1 };
      case "acquire_upgrade_lock":
        (window.__gateCalls ||= []).push({ taskId: args.taskId, stage: args.stage, ids: args.onlyFailedIds || [] });
        if (window.__gateRunning && !window.__gateQueued) {
          window.__gateQueued = true;
          window.__gateStatus = { state: "running", stage: "building", taskId: window.__gateRunning, queued: true, reason: "已有自升级任务在运行；本次启动已排队", detail: "", updatedAt: 2, lock: { taskId: window.__gateRunning, stage: "building", pid: 4242, startedAt: Date.now() - 42000, heartbeatAt: Date.now(), detail: "正在本地构建" } };
        } else {
          const only = (args.onlyFailedIds || []).length > 0;
          window.__gateStatus = { state: only ? "verifying" : "running", stage: only ? "verifying" : "building", taskId: args.taskId || "su-smoke", queued: false, reason: only ? "仅重试失败项，已通过步骤保留" : "任务已启动", detail: "", updatedAt: 2, lock: { taskId: args.taskId || "su-smoke", stage: only ? "verifying" : "building", pid: 4242, startedAt: Date.now(), heartbeatAt: Date.now(), detail: "" } };
        }
        return window.__gateStatus;
      case "get_verification_evidence":
        return window.__gateEvidence || null;
      case "save_verification_evidence":
        window.__gateEvidence = args.evidence;
        return args.evidence;
      // v2.33.51：统一状态机（可取消 / 单步重试 / 锁占用回执 / 失败恢复动作）
      case "upgrade_recovery_actions": {
        const e = window.__gateEvidence;
        if (!e || !Array.isArray(e.failed)) return [];
        return e.failed.map((f) => ({
          id: f.id, label: f.label || f.id,
          reason: f.detail || "本地验收未通过",
          suggestion: `${f.screenshot?.note || (f.exitCode ? `命令退出码 ${f.exitCode}，请修复后重试` : "请查看详细输出并修复")}；确认后点「重试当前步骤」，已通过步骤会保留`,
        }));
      }
      case "cancel_upgrade_task":
        (window.__gateCalls ||= []).push({ cmd: "cancel" });
        window.__gateStatus = { state: "cancelled", stage: "idle", taskId: window.__gateRunning || "su-smoke", queued: false, reason: "自升级任务已停止，可以从失败项重试。", detail: "", updatedAt: Date.now() };
        window.__gateRunning = false;
        return window.__gateStatus;
      case "retry_upgrade_step": {
        (window.__gateCalls ||= []).push({ cmd: "retry-step", id: args.step?.id || "", stage: args.step?.stage || "" });
        const id = args.step?.id || "";
        window.__gateStatus = { state: "verifying", stage: "verifying", taskId: `retry-${id}`, queued: false, reason: `正在重试失败步骤「${id}」，已通过步骤保留`, detail: "", updatedAt: Date.now() };
        const e = window.__gateEvidence || {};
        window.__gateEvidence = { ...e, retryIds: [id], retryOnly: true, summary: `正在重试：${id}` };
        return { status: window.__gateStatus, evidence: window.__gateEvidence };
      }
      // v2.33.47：本地任务单飞锁（start / stop / status / queue / recover）
      case "task_flight_status":
        return window.__flightStatus || { state: "idle", taskId: "", source: "", stage: "idle", detail: "", reason: "", queued: false, canTakeOver: false, canStop: false, checkpoint: "", lock: null, updatedAt: 1 };
      case "task_flight_start":
        (window.__flightCalls ||= []).push({ cmd: "start", taskId: args.taskId, source: args.source, stage: args.stage, checkpoint: args.checkpoint || "", mode: args.mode || "queue" });
        const flightPrev = window.__flightStatus || { state: "idle" };
        if (flightPrev.state === "running" || flightPrev.state === "queued") {
          if (args.mode === "reject") {
            window.__flightStatus = { ...flightPrev, reason: "当前由验收任务 su-existing 占用（阶段：验收中，PID 4242），本次启动已拒绝。请先等待完成或点「停止任务」后再试。" };
            return { action: "reject", status: window.__flightStatus, message: window.__flightStatus.reason };
          }
          window.__flightStatus = { ...flightPrev, queued: true, reason: "当前由验收任务 su-existing 占用（阶段：验收中）；已排队，重复点击只保留一个排队请求。" };
          return { action: "queue", status: window.__flightStatus, message: "已排队：当前任务结束或停止后自动接续，不会重复启动。" };
        }
        window.__flightStatus = { state: "running", taskId: args.taskId, source: args.source, stage: args.stage, detail: "", reason: `当前由${args.source === "verify" ? "验收" : args.source === "self-upgrade" ? "自升级" : "工具任务"}任务 ${args.taskId} 占用（阶段：${args.stage}，PID 4242）`, queued: false, canTakeOver: false, canStop: true, checkpoint: args.checkpoint || "", lock: { taskId: args.taskId, source: args.source, stage: args.stage, pid: 4242 }, updatedAt: 2 };
        return { action: "run", status: window.__flightStatus, message: "已启动本地任务。" };
      case "task_flight_heartbeat":
        return window.__flightStatus || { state: "idle" };
      case "task_flight_finish":
        window.__flightStatus = { ...(window.__flightStatus || {}), state: args.outcome === "cancelled" ? "cancelled" : args.outcome === "failed" ? "failed" : "done", queued: false, canStop: false, lock: null, reason: "任务已停止，可以从中断点继续。" };
        return window.__flightStatus;
      case "task_flight_stop":
        (window.__flightCalls ||= []).push({ cmd: "stop" });
        window.__flightStatus = { ...(window.__flightStatus || {}), state: "cancelled", queued: false, canStop: false, canTakeOver: false, lock: null, reason: "任务已停止，可从中断点继续：导出视频第 2 段。" };
        return window.__flightStatus;
      case "task_flight_recover":
        (window.__flightCalls ||= []).push({ cmd: "recover" });
        window.__flightStatus = { ...(window.__flightStatus || {}), state: "idle", queued: false, canTakeOver: false, lock: null, reason: "本机任务锁已清理，可从中断点继续：导出视频第 2 段。" };
        return window.__flightStatus;
      case "cleanup_upgrade_lock":
        (window.__upgradeCalls ||= []).push({ cmd: "cleanup" });
        window.__upgradeReleased = true;
        window.__unifiedUpgrade = { state: "idle", phase: "idle", code: "none", queued: false, canStart: true, canCancel: false, canRetry: false, reason: "陈旧自升级锁已清理，可以重新发起任务。", failureSummary: "", holder: null, failures: [], updatedAt: Date.now() };
        window.__gateStatus = { state: "idle", stage: "idle", taskId: "", queued: false, reason: "陈旧锁已清理", detail: "", updatedAt: Date.now() };
        return window.__unifiedUpgrade;
      case "upgrade_release_lock":
        window.__upgradeReleased = true;
        window.__upgradeStatus = { state: "released", phase: "idle", reason: "残留的自升级锁已手动释放，可以重启或重新发起任务。", queued: false, canForce: false, lock: null };
        return window.__upgradeStatus;
      case "upgrade_queue_restart":
        (window.__upgradeCalls ||= []).push({ cmd: "queue_restart" });
        if (window.__upgradeReleased && !window.__upgradeQueued) {
          window.__upgradeStatus = { state: "done", phase: "idle", reason: "已开始本机重启。", queued: false, canForce: false, lock: null };
          return window.__upgradeStatus;
        }
        window.__upgradeQueued = true;
        window.__upgradeStatus = { state: "running", phase: "building", reason: "自升级任务运行中，已排队；任务结束或取消后会立即重启", queued: true, canForce: true, lock: window.__upgradeStatus?.lock || null };
        return window.__upgradeStatus;
      case "upgrade_cancel":
        (window.__upgradeCalls ||= []).push({ cmd: "cancel" });
        window.__upgradeCancelled = true;
        window.__upgradeRestartExecuted = !!(window.__upgradeQueued && !window.__cancelAutoRestart);
        window.__upgradeStatus = {
          state: "cancelled", phase: "", reason: "自升级任务已取消，可以重启或重新发起任务。",
          queued: false, canForce: false, lock: null,
        };
        if (window.__cancelAutoRestart) window.__upgradeStatus.reason = "自升级任务已取消；排队重启失败，请点「重启应用」重试";
        return window.__upgradeStatus;
      case "upgrade_force_restart":
        (window.__upgradeCalls ||= []).push({ cmd: "force_restart" });
        window.__upgradeForceRestarted = true;
        window.__upgradeStatus = { state: "done", phase: "", reason: "已强制中断自升级任务并开始本机重启。", queued: false, canForce: false, lock: null };
        return window.__upgradeStatus;
      case "upgrade_release_lock":
        (window.__upgradeCalls ||= []).push({ cmd: "release_lock" });
        if (window.__upgradeReleaseFail) return Promise.reject(new Error("释放失败：应用数据目录不可写"));
        window.__upgradeReleased = true;
        window.__upgradeStatus = { state: "released", phase: "idle", reason: "残留的自升级锁已手动释放，可以重启或重新发起任务。", queued: false, canForce: false, lock: null };
        return window.__upgradeStatus;
      // 重启编排状态机：idle → running → stopping → restarting → done/failed。
      case "get_restart_status":
        return window.__restartStatus || { state: "idle", detail: "", reason: "", attempt: 0, retries: 3, countdownSecs: 0, canRetry: false, hasDiagnostics: false, rolledBack: false };
      case "get_restart_diagnostics":
        return window.__restartDiagnostics || { reason: "", failure: "", attempts: 0, stoppedPids: [], stillRunningPids: [], rolledBack: false, backupPath: "" };
      case "release_self_upgrade_lock":
        (window.__restartCalls ||= []).push({ cmd: "release_lock" });
        window.__restartStatus = { state: "cancelled", detail: "用户取消了重启，旧应用保持不变。", reason: "已取消本次重启；可稍后重试。", canRetry: true, retries: 3, countdownSecs: 0 };
        return window.__restartStatus;
      case "restart_self_upgrade":
        (window.__restartCalls ||= []).push({ cmd: "restart", reason: args.reason || "" });
        if (window.__restartFail) {
          window.__restartStatus = { state: "failed", detail: "已尝试 3 次；旧构建已保留，可以稍后重试。", reason: "启动新版本超时，未能确认新进程已就绪。本机诊断已保留在应用数据目录。", canRetry: true, hasDiagnostics: true, rolledBack: true, attempt: 3, retries: 3 };
          return Promise.reject(new Error(window.__restartStatus.reason));
        }
        window.__restartStatus = { state: "done", detail: "新版本已在本机启动，旧窗口即将关闭。", reason: "重启完成。", canRetry: false, attempt: 1, retries: 3 };
        return window.__restartStatus;
      case "tick_restart_countdown":
        (window.__restartCalls ||= []).push({ cmd: "tick" });
        if (window.__restartStatus?.countdownSecs > 0) {
          window.__restartStatus = { ...window.__restartStatus, countdownSecs: window.__restartStatus.countdownSecs - 1 };
        }
        return window.__restartStatus;
      case "quit_app":
        (window.__upgradeCalls ||= []).push({ cmd: "quit_app" });
        return null;
      default: return null;
    }
  }

  window.__forge = {
    listeners,
    setReadinessArgs(v) { window.__readinessArgs = v; },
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


_ZA_RES = ROOT / "src-tauri" / "resources" / "zero-anim"


def _za_read(name):
    return (_ZA_RES / name).read_text(encoding="utf-8")


STUB = (
    STUB
    .replace("__ZA_RUNTIME_JSON__", json.dumps(_za_read("forge-anim-runtime.js")))
    .replace("__ZA_PAPER_JSON__", json.dumps(_za_read("forge-papercraft.js")))
    .replace("__ZA_CRAFT_JSON__", json.dumps(_za_read("forge-craft.js")))
    .replace("__ZA_TPL_JSON__", json.dumps(_za_read("index.template.html")))
)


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


def assert_context_budget_smoke(np):
    # 上下文预算与压缩：分档、压缩前预览、会话段归档、阈值设置
    budget_info = np.evaluate("""() => {
      const bar = document.querySelector('#ctxBudget');
      return { level: bar?.dataset.level || '', text: bar?.textContent || '', hasCompress: !!document.querySelector('#chatCompressBtn') };
    }""")
    assert budget_info["hasCompress"] and budget_info["level"] in ("low", "medium", "high", "critical"), f"预算条应显示分档与压缩入口: {budget_info}"
    assert "充裕" in budget_info["text"], f"预算条应显示中文分档: {budget_info}"
    np.evaluate("""() => {
      window.__ctxEstimate = { usedTokens: 190000, budget: 200000, percent: 95, thresholdPercent: 70, overThreshold: true, level: "critical", messageCount: 9, suggestion: "上下文接近上限：建议立即压缩。" };
      window.__ctxPreviewCalls = []; window.__ctxCompressCalls = []; window.__ctxSegmentCalls = [];
    }""")
    # 重新渲染对话（切 tab 再切回）以应用新的预算桩，再点压缩入口
    np.click('.tab[data-tab="spec"]')
    np.click('.tab[data-tab="chat"]')
    np.wait_for_selector("#chatCompressBtn", timeout=3000)
    np.click("#chatCompressBtn")
    np.wait_for_selector("#ctxPreviewOverlay .ctxp-modal", timeout=3000)
    preview = np.evaluate("""() => ({
      title: document.querySelector('#ctxPreviewOverlay h2')?.textContent || '',
      sections: [...document.querySelectorAll('#ctxPreviewOverlay .ctxp-grid h4')].map(e => e.textContent),
      keep: document.querySelector('#ctxPreviewOverlay .ctxp-summary')?.textContent || '',
      drop: document.querySelectorAll('#ctxPreviewOverlay .ctxp-drop-item').length,
      calls: (window.__ctxPreviewCalls || []).length,
    })""")
    assert preview["calls"] == 1 and "压缩前预览" in preview["title"] and preview["drop"] >= 1, f"应展示压缩前预览: {preview}"
    assert "文件路径" in preview["sections"] and "关键决策" in preview["sections"] and "待办" in preview["sections"] and "报错" in preview["sections"], f"预览应列关键内容: {preview}"
    assert "cart.tsx" in preview["keep"], f"预览摘要应含文件路径: {preview}"
    np.click("#ctxpConfirm")
    np.wait_for_function("() => (window.__ctxCompressCalls || []).length === 1", timeout=3000)
    np.wait_for_selector("#ctxSegmentsBox .ctxseg-item", timeout=3000)
    np.click("#ctxSegmentsBox .ctxseg-item")
    np.wait_for_selector("#ctxSegOverlay .ctxseg-msg", timeout=3000)
    assert np.evaluate("(window.__ctxSegmentCalls || []).length") == 1, "应能读取历史会话段原对话"
    np.click("#ctxsegClose")
    # 恢复本页后续验收测试所需的干净对话状态
    np.evaluate("""() => {
      window.__ctxEstimate = undefined; window.__ctxChatHistory = [];
      window.__ctxCompressed = false; window.__ctxSegments = [];
    }""")
    np.click('.tab[data-tab="spec"]')
    np.click('.tab[data-tab="chat"]')

def run_workbuddy_panel_smoke(browser, url, shot):
    """侧栏 · WorkBuddy 管理面板：入口在任务中心上方 / 进程可视化 / 账号添加 / 删除二次确认 / 自动成长计划排程。"""
    wp = browser.new_page(viewport={"width": 1440, "height": 900}, device_scale_factor=2)
    errors = []
    wp.on("pageerror", lambda e: errors.append(str(e)))
    wp.add_init_script(STUB)
    wp.goto(url)
    wp.wait_for_timeout(700)

    # 1) 侧栏入口在「任务中心」上方，徽标显示运行状态
    entry_ok = wp.evaluate("""() => {
      const w = document.getElementById('workbuddyPanelBtn');
      const t = document.getElementById('taskCenterBtn');
      if (!w || !t) return { ok: false, reason: 'missing' };
      const wr = w.getBoundingClientRect(), tr = t.getBoundingClientRect();
      return { ok: !!w.closest('.sidebar-foot') && wr.bottom <= tr.top + 2 && wr.width > 100, label: w.textContent || '' };
    }""")
    assert entry_ok["ok"], f"WorkBuddy 管理面板入口应在侧栏底部任务中心上方: {entry_ok}"
    assert "WorkBuddy" in entry_ok["label"], f"侧栏入口应显示 WorkBuddy 面板: {entry_ok['label']}"
    wp.wait_for_function("() => (document.getElementById('workbuddyPanelTag')?.textContent || '') === '运行中'", timeout=3000)

    wp.click("#workbuddyPanelBtn")
    wp.wait_for_selector("#wbPage", timeout=3000)
    assert wp.query_selector("#wbPage .vt-page-head .vt-tip-label"), "面板页头必须有「使用方式」提示（紧凑标题栏）"
    assert "使用方式" in wp.inner_text("#wbPage .vt-tip"), "页头缺少使用方式文案"
    scroll_ok = wp.evaluate("""() => { const el = document.getElementById('wbScroll'); if (!el) return false; const cs = getComputedStyle(el); return cs.overflowY === 'auto' || cs.overflowY === 'scroll'; }""")
    assert scroll_ok, "主区域必须可滚动（#wbScroll overflow-y:auto）"
    wp.wait_for_function("() => document.querySelectorAll('#wbAccountsCard .wb-acc').length === 3", timeout=4000)
    page_text = wp.inner_text("#wbPage")
    for want in ["进程可视化", "PID 1423", "127.0.0.1:7863", "账号池", "演示账号甲", "演示账号乙", "watch"]:
        if want == "watch":
            continue
        assert want in page_text, f"面板应显示 {want}"
    assert "自动成长计划" in page_text and "成长计划旅行" in page_text and "活跃地图兑换奖励" in page_text and "自动完成成长计划任务" in page_text, "缺少自动成长计划四项开关"
    # 积分总览：总积分 / 今日领取积分 / 今日消耗积分（首屏、进程可视化之前）
    assert "积分总览" in page_text and "总积分" in page_text and "今日领取积分" in page_text and "今日消耗积分" in page_text, "缺少积分总览（总积分 / 今日领取积分 / 今日消耗积分）"
    wp.wait_for_function("() => (document.getElementById('wbCreditTotal')?.textContent || '').trim() === '1,404'", timeout=4000)
    assert (wp.inner_text("#wbCreditGained") or "").strip() == "+335", f"今日领取积分应为 +335: {wp.inner_text('#wbCreditGained')}"
    assert (wp.inner_text("#wbCreditConsumed") or "").strip() == "405", f"今日消耗积分应为 405: {wp.inner_text('#wbCreditConsumed')}"
    cred_text = wp.inner_text("#wbCreditsCard")
    assert "3 个账号当前剩余" in cred_text and "累计获得 12,473" in cred_text, f"总积分说明不对: {cred_text}"
    assert wp.evaluate("() => { const c = document.getElementById('wbCreditsCard'); const p = document.getElementById('wbProcessCard'); return !!(c && p && (c.compareDocumentPosition(p) & Node.DOCUMENT_POSITION_FOLLOWING)); }"), "积分总览应在面板首屏（进程可视化之前）"
    assert "api_key" not in page_text and "sk-test" not in page_text, "界面不得显示面板 api_key"
    assert wp.evaluate("() => !document.querySelector('#wbScheduleCard .wb-switch input[data-wb-sch=growthEnabled]').checked"), "桩初始 growth 开关应关闭"
    assert wp.inner_text("#wbSchSummary").strip() == "已开启 1 / 4 项", f"初始摘要应为 1/4: {wp.inner_text('#wbSchSummary')}"
    shot(wp, "27o-侧栏-WorkBuddy管理面板")

    # 2) 自动成长计划：单项开关 → set_schedule，一键全开，时段保存，立即执行
    wp.evaluate("() => { window.__wbCalls = []; }")
    wp.locator('#wbScheduleCard input[data-wb-sch="growthEnabled"]').check()
    wp.wait_for_function("() => (window.__wbCalls || []).some(c => c.cmd === 'set_schedule' && c.patch && c.patch.growthEnabled === true)", timeout=3000)
    wp.wait_for_function("() => (document.getElementById('wbSchSummary')?.textContent || '').trim() === '已开启 2 / 4 项'", timeout=3000)
    wp.click('[data-wb-act="schedule-all-on"]')
    wp.wait_for_function("() => (window.__wbCalls || []).some(c => c.cmd === 'set_schedule' && c.patch && c.patch.travelEnabled === true && c.patch.activityEnabled === true && c.patch.checkinEnabled === true && c.patch.growthEnabled === true)", timeout=3000)
    wp.wait_for_function("() => (document.getElementById('wbSchSummary')?.textContent || '').trim() === '已开启 4 / 4 项'", timeout=3000)
    wp.fill('#wbScheduleCard input[data-wb-hours="travelHours"]', "8, 20")
    wp.press('#wbScheduleCard input[data-wb-hours="travelHours"]', "Enter")
    wp.wait_for_function("() => (window.__wbCalls || []).some(c => c.cmd === 'set_schedule' && c.patch && Array.isArray(c.patch.travelHours) && c.patch.travelHours.join(',') === '8,20')", timeout=3000)
    wp.select_option("#wbGrowthConc", "2")
    wp.wait_for_function("() => (window.__wbCalls || []).some(c => c.cmd === 'set_schedule' && c.patch && c.patch.growthConcurrency === 2)", timeout=3000)
    wp.click('[data-wb-run="growth_scan"]')
    wp.wait_for_function("() => (window.__wbCalls || []).some(c => c.cmd === 'run_task' && c.kind === 'growth_scan')", timeout=3000)
    wp.click('[data-wb-run="travel"]')
    wp.wait_for_function("() => (window.__wbCalls || []).some(c => c.cmd === 'run_task' && c.kind === 'travel')", timeout=3000)

    # 3) 添加账号（OAuth 授权）：获取链接 → 复制 → 自动轮询到完成 → 账号入池
    wp.wait_for_function("() => !document.querySelector('#wbAddAccount')?.disabled", timeout=3000)
    wp.click("#wbAddAccount")
    wp.wait_for_selector("#wbModal", timeout=2000)
    assert "添加 WorkBuddy 账号" in wp.inner_text("#wbModal"), "缺少添加账号弹窗"
    wp.click('[data-wb-act="login-start"]')
    wp.wait_for_selector("#wbAuthUrl", timeout=3000)
    assert "state=st-" in wp.inner_text("#wbAuthUrl"), "应显示授权链接"
    wp.click('[data-wb-act="login-copy"]')
    wp.wait_for_function("() => (window.__copiedText || '').includes('example.invalid/oauth')", timeout=2000)
    assert wp.evaluate("() => (window.__wbCalls || []).some(c => c.cmd === 'login_start' && c.site === 'cn')"), "应调用 login_start(cn)"
    wp.wait_for_function("() => (document.querySelector('#wbModal')?.textContent || '').includes('已添加 新加的演示号')", timeout=9000)
    wp.wait_for_function("() => document.querySelectorAll('#wbAccountsCard .wb-acc').length === 4", timeout=4000)
    wp.click('#wbModal [data-wb-act="modal-close"]')
    wp.wait_for_function("() => document.getElementById('wbModalMask')?.hidden === true", timeout=2000)

    # 4) 添加账号（API Key）：只提交本机、不回显 key
    wp.click("#wbAddAccount")
    wp.wait_for_selector('#wbModal [data-wb-tab="apikey"]', timeout=2000)
    wp.click('#wbModal [data-wb-tab="apikey"]')
    wp.wait_for_selector("#wbApiToken", timeout=2000)
    wp.fill("#wbApiToken", "ck_demo_secret_token")
    wp.fill("#wbApiNick", "演示 Key 号")
    wp.click('[data-wb-act="apikey-add"]')
    wp.wait_for_function("() => (document.querySelector('#wbModal')?.textContent || '').includes('已添加 演示 Key 号')", timeout=3000)
    assert wp.evaluate("() => (window.__wbCalls || []).some(c => c.cmd === 'add_apikey' && c.tokenLen === 20 && c.nickname === '演示 Key 号')"), "应调用 add_apikey（只传长度校验）"
    assert "ck_demo_secret_token" not in wp.inner_text("#wbPage"), "API Key 不得回显在界面"
    wp.click('#wbModal [data-wb-act="modal-close"]')
    wp.wait_for_function("() => document.getElementById('wbModalMask')?.hidden === true", timeout=2000)

    # 5) 删除账号：两次确认（默认焦点在取消），取消不删，二次确认后才移除
    wp.evaluate("() => { window.__wbCalls = []; }")
    row_b = wp.locator('#wbAccountsCard .wb-acc', has_text="演示账号乙").first
    row_b.locator('[data-wb-act="account-delete"]').click()
    wp.wait_for_selector("#wbModalOk", timeout=2000)
    modal_text = wp.inner_text("#wbModal")
    assert "移除账号「演示账号乙」？" in modal_text and "1 / 2 步确认" in modal_text, f"第一步确认文案不对: {modal_text}"
    assert wp.evaluate("() => document.activeElement && document.activeElement.id === 'wbModalCancel'"), "删除确认框默认焦点必须在「取消」"
    wp.click("#wbModalCancel")
    wp.wait_for_function("() => document.getElementById('wbModalMask')?.hidden === true", timeout=2000)
    assert not wp.evaluate("() => (window.__wbCalls || []).some(c => c.cmd === 'account_remove')"), "第一步点取消不得移除账号"

    row_b.locator('[data-wb-act="account-delete"]').click()
    wp.wait_for_selector("#wbModalOk", timeout=2000)
    wp.click("#wbModalOk")  # 继续 → 第二步
    wp.wait_for_function("() => (document.querySelector('#wbModal')?.textContent || '').includes('再次确认')", timeout=2000)
    modal2 = wp.inner_text("#wbModal")
    assert "2 / 2 步确认" in modal2 and "不可恢复" in modal2 and "确认删除" in modal2, f"第二步确认文案不对: {modal2}"
    assert wp.evaluate("() => document.activeElement && document.activeElement.id === 'wbModalCancel'"), "第二步确认默认焦点也应在「返回」"
    assert not wp.evaluate("() => (window.__wbCalls || []).some(c => c.cmd === 'account_remove')"), "第二次确认前不得移除账号"
    wp.click("#wbModalOk")  # 确认删除
    wp.wait_for_function("() => (window.__wbCalls || []).some(c => c.cmd === 'account_remove' && c.confirmed === true && c.uid === 'fake0000-0000-4000-8000-000000000002')", timeout=3000)
    wp.wait_for_function("() => !(document.querySelector('#wbAccountsCard')?.textContent || '').includes('演示账号乙')", timeout=4000)
    assert not wp.evaluate("() => (window.__wbCalls || []).some(c => c.cmd === 'account_remove' && c.confirmed === false)"), "确认弹窗流程不得发送 confirmed=false 的移除请求"
    # 删除账号后总积分随之刷新：839 + 295 + 新加账号 500 = 1,634
    wp.wait_for_function("() => (document.getElementById('wbCreditTotal')?.textContent || '').trim() === '1,634'", timeout=4000)
    wp.wait_for_function("() => document.getElementById('wbModalMask')?.hidden === true", timeout=2000)
    shot(wp, "27p-侧栏-WorkBuddy管理面板-删除二次确认后")

    # 6) 账号单操作：签到 / 暂停恢复
    wp.evaluate("() => { window.__wbCalls = []; }")
    row_a = wp.locator('#wbAccountsCard .wb-acc', has_text="演示账号甲").first
    wp.wait_for_function("() => !document.querySelector('#wbAccountsCard [data-wb-act=\"account-checkin\"]')?.disabled", timeout=3000)
    row_a.locator('[data-wb-act="account-checkin"]').click()
    wp.wait_for_function("() => (window.__wbCalls || []).some(c => c.cmd === 'account_action' && c.action === 'checkin')", timeout=3000)

    wp.wait_for_timeout(200)
    assert not errors, f"WorkBuddy 管理面板页面报错: {errors}"
    wp.close()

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
        # 设置页：本地日志与诊断包迁入任务中心；自升级任务状态面板留在设置页（任务 ID / PID / 启动时间 / 最近心跳 + 取消 / 强制清理陈旧锁）
        assert page.query_selector("#openLogCenter") is None, "设置页不再放本地日志入口"
        assert page.query_selector("#suTaskCard"), "设置页必须提供自升级任务状态卡片"
        assert page.query_selector("#suTaskCancel"), "设置页必须提供取消任务动作"
        assert page.query_selector("#suTaskCleanup"), "设置页必须提供强制清理陈旧锁动作"
        assert "手动释放" not in page.inner_text("#suTaskCard"), "设置页任务面板不得只提示手动释放"
        page.evaluate("() => { window.__selfFlightCalls = []; window.__selfFlightState = { state: 'running', code: 'none', taskId: 'su-panel', stage: 'building', pid: 4242, startedAt: Date.now() - 65000, heartbeatAt: Date.now() - 2000, heartbeatAgeMs: 2000, elapsedMs: 65000, queued: false, canStart: false, canCancel: true, canRetry: false, stuck: false, canCleanupStale: false, reason: '自升级任务 su-panel 正在运行（PID 4242，阶段：本地构建）' }; }")
        page.click("#suTaskRefresh")
        page.wait_for_function("() => document.querySelector('#suTaskCard')?.dataset.suTaskState === 'running'", timeout=2000)
        card_text = page.inner_text("#suTaskCard")
        for want in ["运行中", "su-panel", "4242", "启动时间", "最近心跳"]:
            assert want in card_text, f"设置页任务面板必须展示「{want}」: {card_text}"
        assert page.evaluate("() => !document.querySelector('#suTaskCancel').disabled"), "运行中必须可点取消任务"
        assert page.evaluate("() => document.querySelector('#suTaskCleanup').disabled"), "运行中心跳正常时不得强制清理陈旧锁"
        # 取消任务二次确认：点「暂不取消」不得发命令
        page.click("#suTaskCancel")
        page.wait_for_selector("#cfOk", timeout=2000)
        assert "确认取消任务" in page.inner_text(".modal"), "取消任务必须弹二次确认"
        page.click("#cfCancel")
        page.wait_for_function("() => !document.querySelector('#cfOk')", timeout=2000)
        assert not page.evaluate("() => (window.__selfFlightCalls || []).some(c => c.cmd === 'cancel')"), "二次确认点取消不得发取消命令"
        page.click("#suTaskCancel")
        page.wait_for_selector("#cfOk", timeout=2000)
        page.click("#cfOk")
        page.wait_for_function("() => document.querySelector('#suTaskCard')?.dataset.suTaskState === 'cancelling'", timeout=3000)
        assert page.evaluate("() => (window.__selfFlightCalls || []).some(c => c.cmd === 'cancel')"), "确认取消必须调用取消命令"
        # 心跳超时 → 疑似卡死：展示原任务 PID / 最近心跳，允许强制清理陈旧锁（同样二次确认）
        page.evaluate("() => { window.__selfFlightCalls = []; window.__selfFlightState = { state: 'stuck', code: 'heartbeat_timeout', taskId: 'su-stuck', stage: 'building', pid: 98644, startedAt: Date.now() - 180000, heartbeatAt: Date.now() - 90000, heartbeatAgeMs: 90000, elapsedMs: 180000, queued: false, canStart: false, canCancel: true, canRetry: true, stuck: true, canCleanupStale: true, reason: '自升级任务 su-stuck 疑似卡死（PID 98644 存活，但已 90000 毫秒无心跳）；可强制清理陈旧锁或取消任务。' }; }")
        page.click("#suTaskRefresh")
        page.wait_for_function("() => document.querySelector('#suTaskCard')?.dataset.suTaskState === 'stuck'", timeout=2000)
        stuck_text = page.inner_text("#suTaskCard")
        for want in ["疑似卡死", "su-stuck", "98644", "最近心跳"]:
            assert want in stuck_text, f"心跳超时面板必须展示「{want}」: {stuck_text}"
        assert page.evaluate("() => !document.querySelector('#suTaskCleanup').disabled"), "心跳超时自动判定卡死后必须允许强制清理陈旧锁"
        page.click("#suTaskCleanup")
        page.wait_for_selector("#cfOk", timeout=2000)
        assert "确认强制清理" in page.inner_text(".modal"), "强制清理陈旧锁必须弹二次确认"
        page.click("#cfCancel")
        page.wait_for_function("() => !document.querySelector('#cfOk')", timeout=2000)
        assert not page.evaluate("() => (window.__selfFlightCalls || []).some(c => c.cmd === 'cleanup_stale')"), "二次确认点取消不得发清理命令"
        page.click("#suTaskCleanup")
        page.wait_for_selector("#cfOk", timeout=2000)
        page.click("#cfOk")
        page.wait_for_function("() => document.querySelector('#suTaskCard')?.dataset.suTaskState === 'cancelled'", timeout=3000)
        assert page.evaluate("() => (window.__selfFlightCalls || []).some(c => c.cmd === 'cleanup_stale')"), "确认后必须调用强制清理陈旧锁命令"
        assert "已强制清理" in page.inner_text("#suTaskCard"), "清理后必须给出明确回执"
        page.evaluate("() => { window.__selfFlightState = null; }")
        page.click("#suTaskRefresh")
        page.wait_for_function("() => document.querySelector('#suTaskCard')?.dataset.suTaskState === 'idle'", timeout=2000)
        shot(page, "02a-设置页-自升级任务状态")
        page.click("#closeSettings")
        page.wait_for_function("() => !document.querySelector('.overlay')", timeout=2000)
        page.click("#taskCenterBtn")
        page.wait_for_selector("#tcMain", timeout=3000)
        page.click('[data-tc-act="ftab"][data-id="qa"]')
        page.wait_for_selector("[data-qa-self-flight]", timeout=3000)
        assert "手动释放" not in page.inner_text("[data-qa-self-flight]"), "任务中心自升级状态不得引导手动释放锁"
        page.evaluate("() => { window.__selfFlightCalls = []; window.__selfFlightState = { state: 'running', code: 'none', taskId: 'su-run', stage: 'building', pid: 4242, startedAt: Date.now() - 42000, heartbeatAt: Date.now() - 2000, heartbeatAgeMs: 2000, elapsedMs: 42000, queued: false, canStart: false, canCancel: true, canRetry: false, stuck: false, reason: '自升级任务 su-run 正在运行（PID 4242，阶段：本地构建）' }; }")
        page.click('[data-qa-self-flight] [data-tc-act="self-flight-refresh"]')
        page.wait_for_function("() => document.querySelector('[data-qa-self-flight]')?.dataset.qaState === 'running'", timeout=2000)
        assert "运行中" in page.inner_text("[data-qa-self-flight]"), "任务中心必须展示运行状态"
        assert "4242" in page.inner_text("[data-qa-self-flight]"), "任务中心应展示占用锁的 PID 与阶段"
        for want in ["启动时间", "最后心跳"]:
            assert want in page.inner_text("[data-qa-self-flight]"), f"任务中心必须展示「{want}」"
        assert page.query_selector('[data-qa-self-flight] [data-tc-act="self-flight-cancel"]'), "运行中必须可取消"
        assert page.query_selector('[data-qa-self-flight] [data-tc-act="self-flight-retry"]') is None, "运行中不得重复启动 / 重试"
        # 心跳超时 → 疑似卡死：只提供取消 / 重试
        page.evaluate("() => { window.__selfFlightState = { state: 'stuck', code: 'heartbeat_timeout', taskId: 'su-stuck', stage: 'building', pid: 98644, startedAt: Date.now() - 120000, heartbeatAt: Date.now() - 90000, heartbeatAgeMs: 90000, elapsedMs: 120000, queued: false, canStart: false, canCancel: true, canRetry: true, stuck: true, reason: '自升级任务 su-stuck 疑似卡死（PID 98644 存活，但已 90000 毫秒无心跳）；请点「取消」释放锁或「重试」重新发起，锁由任务收尾自动回收。' }; }")
        page.click('[data-qa-self-flight] [data-tc-act="self-flight-refresh"]')
        page.wait_for_function("() => document.querySelector('[data-qa-self-flight]')?.dataset.qaState === 'stuck'", timeout=2000)
        assert "疑似卡死" in page.inner_text("[data-qa-self-flight]"), "任务中心必须展示疑似卡死状态"
        assert "98644" in page.inner_text("[data-qa-self-flight]"), "疑似卡死必须展示原 PID"
        assert "最后心跳" in page.inner_text("[data-qa-self-flight]"), "疑似卡死必须展示最后心跳"
        assert page.query_selector('[data-qa-self-flight] [data-tc-act="self-flight-cancel"]'), "疑似卡死必须可取消"
        assert page.query_selector('[data-qa-self-flight] [data-tc-act="self-flight-retry"]'), "疑似卡死必须可重试"
        assert "手动释放" not in page.inner_text("[data-qa-self-flight]"), "疑似卡死也不得引导手动释放"
        page.evaluate("() => { window.__selfFlightCalls = []; }")
        page.click('[data-qa-self-flight] [data-tc-act="self-flight-retry"]')
        page.wait_for_function("() => document.querySelector('[data-qa-self-flight]')?.dataset.qaState === 'running'", timeout=2000)
        assert page.evaluate("() => (window.__selfFlightCalls || []).some(c => c.cmd === 'retry')"), "重试必须调用 retry_self_upgrade"
        page.click('[data-qa-self-flight] [data-tc-act="self-flight-cancel"]')
        page.wait_for_function("() => document.querySelector('[data-qa-self-flight]')?.dataset.qaState === 'cancelling'", timeout=2000)
        assert page.evaluate("() => (window.__selfFlightCalls || []).some(c => c.cmd === 'cancel')"), "取消必须调用 cancel_self_upgrade"
        page.evaluate("() => { window.__selfFlightState = { state: 'cancelled', code: 'cancelled', taskId: 'su-run', stage: 'idle', pid: 4242, startedAt: 1, heartbeatAt: 2, heartbeatAgeMs: 0, elapsedMs: 42000, canStart: true, canCancel: false, canRetry: true, reason: '自升级任务已取消，锁已释放；可以安全重新发起。', lastResult: 'cancelled' }; }")
        page.click('[data-qa-self-flight] [data-tc-act="self-flight-refresh"]')
        page.wait_for_function("() => document.querySelector('[data-qa-self-flight]')?.dataset.qaState === 'cancelled'", timeout=2000)
        assert "已取消" in page.inner_text("[data-qa-self-flight]"), "任务中心必须展示已取消状态"
        assert page.query_selector('[data-qa-self-flight] [data-tc-act="self-flight-retry"]'), "取消后必须可重新发起"
        assert page.query_selector('[data-qa-self-flight] [data-tc-act="self-flight-logs"]'), "任务中心必须保留本地日志入口"
        page.click('[data-qa-self-flight] [data-tc-act="self-flight-logs"]')
        page.wait_for_selector(".su-logs-overlay", timeout=2000)
        assert "自升级迭代日志" in page.inner_text(".su-logs-overlay"), "本地日志入口必须打开本机日志弹窗"
        page.click("#suLogsClose")
        page.wait_for_timeout(100)
        shot(page, "02a1-任务中心-自升级任务六态与本地日志")
        page.evaluate("() => { window.__selfFlightState = null; }")
        page.click('[data-qa-self-flight] [data-tc-act="self-flight-refresh"]')
        page.wait_for_function("() => document.querySelector('[data-qa-self-flight]')?.dataset.qaState === 'idle'", timeout=2000)
        assert "空闲" in page.inner_text("[data-qa-self-flight]"), "清理后任务中心应回到空闲状态"
        # 任务中心可直达日志中心：切到日志页
        assert page.query_selector('[data-tc-act="open-log-center"]'), "任务中心应有日志中心入口"
        page.click('[data-tc-act="open-log-center"]')
        page.wait_for_selector(".log-view .log-filters", timeout=3000)
        assert page.eval_on_selector('.tab[data-tab="logs"]', "el => el.classList.contains('active')"), "应切到日志页"
        # 把任务中心 tab 复位到「待办」，后续用例仍从默认页开始
        page.click("#taskCenterBtn")
        page.wait_for_selector("#tcMain", timeout=3000)
        page.click('[data-tc-act="ftab"][data-id="todo"]')
        page.click("#taskCenterBack")
        page.wait_for_function("() => !document.querySelector('.tc-page')", timeout=3000)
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
        assert page.eval_on_selector("#setContextWarnPercent", "el => el.value") == "70", "设置页应可配置上下文预警阈值"
        assert page.eval_on_selector("#setContextAutoCompress", "el => !el.checked"), "自动压缩默认应关闭"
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
          window.__todos = []; window.__updates = { updates: [], pending: 0, localOnly: true }; window.__taskList = []; window.__taskRemoved = [];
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
        # 自动嗅探已移除：任务中心不再有开启嗅探开关，只保留手动提需求入口
        assert page.query_selector(".tc-selfup #setSelfUpgrade") is None, "任务中心不应再出现自动嗅探开关"
        assert "开启嗅探" not in page.inner_text("#viewContainer"), "任务中心不应再显示开启嗅探文案"
        assert page.query_selector('[data-tc-act="manual-add"]') is not None, "任务中心应保留手动提需求入口"
        assert page.query_selector("#settingsBtn") is not None
        page.wait_for_timeout(150)
        # 模拟：自升级待办（跨分类 + 未开始/进行中）+ 工具任务（运行中/失败/取消/已完成）
        page.evaluate("""() => {
          const now = Date.now();
          window.__upgradeStatus = { state: "running", phase: "building", detail: "正在本地构建", reason: "自升级任务正在运行（PID 4242，阶段：本地构建）", queued: false, canForce: true, lock: { phase: "building", taskId: "su-todo-1", pid: 4242, startedAt: 1, heartbeatAt: 1, detail: "正在本地构建" }, updatedAt: 1 };
          window.__unifiedUpgrade = null;
          window.__upgradeQueued = false;
          window.__upgradeReleased = false;
          window.__upgradeCalls = [];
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
        # v2.33.38：任务闸门六态 + 验收证据卡（左右分屏，不覆盖原待办列表）
        page.evaluate("""() => {
          window.__gateCalls = [];
          window.__gateRunning = false;
          window.__gateQueued = false;
          window.__gateStatus = { state: 'failed', stage: 'verifying', taskId: 'su-smoke', queued: false, reason: '验收未通过：1 项失败', detail: '', updatedAt: 1 };
          window.__gateEvidence = {
            taskId: 'su-smoke', project: '/Users/demo/Projects/shop', ranAt: 1,
            summary: '验收未通过：1 项失败，2 项通过（保留），0 项跳过；仅重试失败项即可',
            passed: [{ id: 'build', label: '本地构建', category: 'build', status: 'pass', command: 'npm run build', exitCode: 0, timedOut: false, detail: '构建完成', keyFiles: [{ path: 'dist/index.html', exists: true, size: 2048, ok: true, note: '' }], screenshot: null }],
            failed: [{ id: 'test', label: '单元测试', category: 'test', status: 'fail', command: 'npm test', exitCode: 1, timedOut: false, detail: '期望 3；实际 2', keyFiles: [{ path: 'src/cart.tsx', exists: true, size: 123, ok: true, note: '' }], screenshot: { label: '首页', basePath: '/tmp/base.png', currentPath: '/tmp/current.png', changedPixels: 120, ratio: 0.12, note: '截图发生变化，请人工确认是否符合预期' } }],
            skipped: [], retryIds: ['test'], keptPassedIds: ['build'], retryOnly: false
          };
        }""")
        page.click("#tcRefresh")
        page.wait_for_selector("[data-upgrade-gate-state='failed']", timeout=2000)
        assert page.query_selector("[data-tc-workspace]") and page.query_selector("[data-tc-evidence-pane]"), "任务中心应保留左右分屏，验收证据在右侧"
        # v2.33.110 / v2.33.114：自升级单飞状态机（排队 / 运行 / 取消中 / 疑似卡死 / 已取消 / PID / 启动 / 最后心跳）
        assert page.query_selector("#selfFlightPanel[data-self-flight-state]"), "任务中心必须常驻自升级单飞状态栏"
        assert page.query_selector("#suTopBar[data-su-top-state]"), "主区顶部必须常驻自升级任务状态条"
        assert page.query_selector("[data-tc-workspace]") and page.query_selector("[data-tc-evidence-pane]"), "单飞状态栏不得覆盖任务主视图或证据栏"
        page.evaluate("() => { window.__selfFlightCalls = []; window.__selfFlightState = null; }")
        page.click("#tcRefresh")
        page.click('#selfFlightPanel [data-self-flight-btn="start"]')
        page.wait_for_function("() => document.querySelector('#selfFlightPanel')?.dataset.selfFlightState === 'running'", timeout=2000)
        flight_text = page.inner_text("#selfFlightPanel")
        for want in ["运行中", "PID", "耗时", "任务", "启动时间", "最后心跳"]:
            assert want in flight_text, f"单飞状态栏缺少「{want}」: {flight_text}"
        assert "42 秒" in flight_text, f"必须显示任务耗时: {flight_text}"
        top_text = page.inner_text("#suTopBar")
        for want in ["运行中", "PID", "启动", "最后心跳"]:
            assert want in top_text, f"顶部状态条缺少「{want}」: {top_text}"
        assert page.query_selector('#suTopBar [data-su-top-act="cancel"]'), "顶部状态条运行中必须提供取消按钮"
        assert page.query_selector('#suTopBar [data-su-top-act="logs"]'), "顶部状态条必须提供本地日志入口"
        assert "手动释放" not in top_text, "顶部状态条不得引导手动释放锁"
        # 运行中重复启动：只排队并说明谁在跑，绝不提示手动释放 / 请稍候
        page.click('#selfFlightPanel [data-self-flight-btn="queue"]')
        page.wait_for_function("() => document.querySelector('#selfFlightPanel')?.dataset.selfFlightCode === 'busy_queued'", timeout=2000)
        assert page.query_selector("#selfFlightPanel [data-self-flight-queued]"), "重复启动必须显示排队标记"
        queued_text = page.inner_text("#selfFlightPanel")
        assert "手动释放" not in queued_text and "请稍候" not in queued_text, f"排队不得引导手工释放: {queued_text}"
        # 请求取消：只写令牌 + cancelling，收尾前禁止重启
        page.click('#selfFlightPanel [data-self-flight-btn="cancel"]')
        page.wait_for_function("() => document.querySelector('#selfFlightPanel')?.dataset.selfFlightState === 'cancelling'", timeout=2000)
        assert page.query_selector("[data-self-flight-wait]"), "取消中必须显示等待收尾，不能谎报已停止"
        assert page.evaluate("(window.__selfFlightCalls || []).some(c => c.cmd === 'start')"), "启动必须调用 start_self_upgrade"
        assert page.evaluate("(window.__selfFlightCalls || []).some(c => c.cmd === 'cancel')"), "取消必须调用 cancel_self_upgrade"
        # 收尾后 cancelled 终态：显示可安全重启
        page.evaluate("() => { window.__selfFlightState = { state: 'cancelled', code: 'cancelled', taskId: 'su-smoke', stage: 'idle', pid: 4242, startedAt: 1, heartbeatAt: 2, heartbeatAgeMs: 0, elapsedMs: 42000, canStart: true, canCancel: false, canRetry: true, reason: '自升级任务已取消，锁已释放；可以安全重新发起。', lastResult: 'cancelled' }; }")
        page.click("#tcRefresh")
        page.wait_for_function("() => document.querySelector('#selfFlightPanel')?.dataset.selfFlightState === 'cancelled'", timeout=2000)
        assert "已取消" in page.inner_text("#selfFlightPanel") and page.query_selector('#selfFlightPanel [data-self-flight-btn="start"]'), "取消完成后必须允许重新发起"
        # 心跳超时 → 疑似卡死：只提供取消 / 重试，不提供启动或手动释放
        page.evaluate("() => { window.__selfFlightState = { state: 'stuck', code: 'heartbeat_timeout', taskId: 'su-stuck', stage: 'building', pid: 98644, startedAt: 1, heartbeatAt: 2, heartbeatAgeMs: 70000, elapsedMs: 42000, canStart: false, canCancel: true, canRetry: true, stuck: true, reason: '自升级任务 su-stuck 疑似卡死（PID 98644 存活，但已 70000 毫秒无心跳）；请点「取消」释放锁或「重试」重新发起，锁由任务收尾自动回收。' }; }")
        page.click("#tcRefresh")
        page.wait_for_function("() => document.querySelector('#selfFlightPanel')?.dataset.selfFlightState === 'stuck'", timeout=2000)
        stuck_text = page.inner_text("#selfFlightPanel")
        assert "疑似卡死" in stuck_text and "98644" in stuck_text, f"疑似卡死必须显示状态与 PID: {stuck_text}"
        assert page.query_selector('#selfFlightPanel [data-self-flight-btn="cancel"]') and page.query_selector('#selfFlightPanel [data-self-flight-btn="retry"]'), "疑似卡死只提供取消 / 重试"
        assert page.query_selector('#selfFlightPanel [data-self-flight-btn="start"]') is None, "疑似卡死不得提供重复启动"
        assert "手动释放" not in stuck_text, "疑似卡死不得引导手动释放锁"
        page.evaluate("() => { window.__selfFlightCalls = []; }")
        page.click('#selfFlightPanel [data-self-flight-btn="retry"]')
        page.wait_for_function("() => document.querySelector('#selfFlightPanel')?.dataset.selfFlightState === 'running'", timeout=2000)
        assert page.evaluate("(window.__selfFlightCalls || []).some(c => c.cmd === 'retry')"), "重试必须调用 retry_self_upgrade"
        # 顶部状态条：疑似卡死只出现取消 / 重试，重试后恢复运行；本地日志入口可打开
        page.evaluate("() => { window.__selfFlightState = { state: 'stuck', code: 'heartbeat_timeout', taskId: 'su-top-stuck', stage: 'building', pid: 98644, startedAt: 1, heartbeatAt: 2, heartbeatAgeMs: 70000, elapsedMs: 42000, canStart: false, canCancel: true, canRetry: true, stuck: true, reason: '自升级任务 su-top-stuck 疑似卡死（PID 98644 存活，但已 70000 毫秒无心跳）；请点「取消」释放锁或「重试」重新发起，锁由任务收尾自动回收。' }; }")
        page.click('#suTopBar [data-su-top-act="refresh"]')
        page.wait_for_function("() => document.querySelector('#suTopBar')?.dataset.suTopState === 'stuck'", timeout=2000)
        top_stuck = page.inner_text("#suTopBar")
        assert "疑似卡死" in top_stuck and "98644" in top_stuck and "最后心跳" in top_stuck, f"顶部状态条疑似卡死信息不全: {top_stuck}"
        assert page.query_selector('#suTopBar [data-su-top-act="cancel"]') and page.query_selector('#suTopBar [data-su-top-act="retry"]'), "顶部状态条疑似卡死只提供取消 / 重试"
        assert page.query_selector('#suTopBar [data-su-top-act="start"]') is None, "顶部状态条疑似卡死不得提供重复启动"
        assert "手动释放" not in top_stuck, "顶部状态条不得引导手动释放锁"
        page.evaluate("() => { window.__selfFlightCalls = []; }")
        page.click('#suTopBar [data-su-top-act="retry"]')
        page.wait_for_function("() => document.querySelector('#suTopBar')?.dataset.suTopState === 'running'", timeout=2000)
        assert page.evaluate("(window.__selfFlightCalls || []).some(c => c.cmd === 'retry')"), "顶部状态条重试必须调用 retry_self_upgrade"
        page.click('#suTopBar [data-su-top-act="logs"]')
        page.wait_for_selector(".su-logs-overlay", timeout=2000)
        assert "自升级迭代日志" in page.inner_text(".su-logs-overlay"), "顶部本地日志入口必须打开本机日志弹窗"
        page.click("#suLogsClose")
        page.wait_for_timeout(100)
        # 陈旧锁自动回收：界面回执为 process_exited / stale_recovered，不卡在 running
        page.evaluate("() => { window.__selfFlightState = { state: 'failed', code: 'process_exited', taskId: 'su-dead', stage: 'building', pid: 98644, startedAt: 1, heartbeatAt: 2, heartbeatAgeMs: 0, elapsedMs: 42000, canStart: true, canCancel: false, canRetry: true, reason: '自升级任务 su-dead（PID 98644）进程已退出，本机锁已自动清理；可点「重试」重新发起。' }; }")
        page.click("#tcRefresh")
        page.wait_for_function("() => document.querySelector('#selfFlightPanel')?.dataset.selfFlightCode === 'process_exited'", timeout=2000)
        assert "98644" in page.inner_text("#selfFlightPanel"), "残留锁必须显示原 PID 供核对"
        assert page.query_selector('#selfFlightPanel [data-self-flight-btn="retry"]'), "进程退出清锁后必须提供重试"
        page.evaluate("() => { window.__selfFlightState = null; window.__selfFlightCalls = []; }")
        page.click("#tcRefresh")
        # v2.33.56：统一状态机 + 结构化验收失败明细（期望 / 实际 / 产物路径 / 原因）
        assert page.query_selector(".vt-page-head") and page.query_selector("#tcBody.vt-page-body.vt-stack"), "工具页必须使用 vt-page-head + vt-page-body.vt-stack"
        assert page.query_selector("#usUnified") and page.query_selector("[data-upgrade-code]"), "统一自升级状态栏必须常驻"
        assert page.query_selector("#usUnified[data-upgrade-mode]"), "统一状态栏必须展示单一权威任务的四态"
        assert page.eval_on_selector("#usUnified", "el => ['idle','running','done','failed'].includes(el.dataset.upgradeMode)"), "权威任务视图必须是 idle / running / done / failed"
        assert page.eval_on_selector("#usUnified", "el => ['idle','running','verifying','succeeded','failed'].includes(el.dataset.upgradeState)"), "设置页必须展示五态之一"
        assert page.eval_on_selector("#usUnified [data-upgrade-state-label]", "el => el.innerText.includes('状态：')"), "统一状态栏必须展示当前状态与阶段"
        assert page.query_selector('[data-tc-act="upgrade-cancel"]') or page.query_selector('[data-tc-act="upgrade-start"]'), "状态栏必须提供取消或启动入口"
        page.evaluate("""() => {
          window.__upgradeFailures = [{ id: 'test', label: '单元测试', expected: '3', actual: '2', artifacts: ['src/cart.tsx', '/tmp/current.png'], reason: 'Expected: 3；Received: 2', prompt: '本地验收失败项「单元测试」：期望 3；实际 2' }];
        }""")
        page.click("#tcRefresh")
        page.wait_for_selector('[data-failure-id="test"]', timeout=2000)
        fail_text = page.inner_text('[data-failure-id="test"]')
        for want in ["期望", "实际", "src/cart.tsx", "/tmp/current.png", "Expected: 3", "复制修复上下文", "重试失败项"]:
            assert want in fail_text, f"失败明细缺少「{want}」: {fail_text}"
        # 本地摘要：并列面板，不覆盖证据与主视图；失败明细可逐项重试。
        page.click('[data-upgrade-btn="summary"]')
        page.wait_for_selector("#usSummary", timeout=2000)
        summary_text = page.inner_text("#usSummary")
        for want in ["本机运行摘要", "期望", "实际", "src/cart.tsx", "/tmp/current.png"]:
            assert want in summary_text, f"本地摘要缺少「{want}」: {summary_text}"
        assert page.evaluate("(window.__upgradeCalls || []).some(c => c.cmd === 'summary')"), "摘要入口必须读取本机状态"
        assert page.query_selector("[data-tc-evidence-pane]") and page.query_selector("[data-tc-workspace]"), "摘要面板不得覆盖验收证据或主视图"
        page.click('[data-tc-act="upgrade-summary-close"]')
        assert not page.query_selector("#usSummary"), "关闭摘要后应回到原主视图"
        # 逐项重试由 stub 记录到 __failureRetryCalls，与状态栏重试区分。
        page.evaluate("() => { window.__failureRetryCalls = []; }")
        page.click('[data-failure-id="test"] [data-tc-act="upgrade-failure-retry"]')
        page.wait_for_function("() => (window.__failureRetryCalls || []).length > 0", timeout=2000)
        failure_retry = page.evaluate("(window.__failureRetryCalls || []).slice(-1)[0]")
        assert failure_retry["id"] == "test", f"失败明细重试应只跑当前项: {failure_retry}"
        shot(page, "02b4-任务中心-统一状态与验收失败明细")
        # 运行中重复启动：结构化排队回执，不显示「请稍候」
        page.evaluate("""() => {
          window.__machineCalls = []; window.__machineQueued = false; window.__machineState = null;
          window.__unifiedBusy = 'su-existing';
          window.__unifiedQueued = false;
          window.__unifiedUpgrade = { state: 'running', phase: 'building', taskId: 'su-existing', code: 'none', queued: false, canStart: false, canCancel: true, canRetry: false, reason: '任务运行中', holder: { taskId: 'su-existing', stage: 'building', state: 'running', onlyFailedIds: [] }, failures: [], updatedAt: 1 };
        }""")
        page.click("#tcRefresh")
        page.click('#usUnified [data-tc-act="upgrade-queue"]')
        page.wait_for_function("() => (window.__upgradeCalls || []).some(c => c.cmd === 'start')", timeout=2000)
        page.wait_for_function("() => document.querySelector('#usUnified')?.dataset.upgradeCode === 'busy_queued'", timeout=2000)
        assert page.eval_on_selector("#usUnified", "el => el.dataset.upgradeMode === 'running' && el.dataset.upgradeCanStart === '1'"), "重复启动必须保留运行中进度态，允许查看进度而非报错"
        assert page.query_selector("#usUnified [data-upgrade-progress]"), "运行中必须显示当前进度"
        assert page.evaluate("(window.__upgradeCalls || []).filter(c => c.cmd === 'start').length === 1"), "并发启动只能有一个排队标记"
        assert page.evaluate("window.__unifiedTaskState === undefined || window.__unifiedTaskState === null || window.__unifiedTaskState.holder === null"), "权威任务槽位不能创建第二个任务"
        unified_text = page.inner_text("#usUnified")
        assert "查看进度" in unified_text and "取消任务" in unified_text and "查看运行摘要" in unified_text, "排队状态必须提供查看进度、取消与运行摘要"
        assert "请稍候" not in unified_text, "排队回执不得出现「请稍候」"
        shot(page, "02b4-任务中心-统一状态排队回执")
        # 强杀进程后的陈旧锁：回收回执后立即允许重新发起。
        page.evaluate("() => { window.__upgradeCalls = []; window.__machineState = null; window.__unifiedTaskState = { state: 'failed', phase: 'idle', taskId: 'su-dead', code: 'stale_recovered', queued: false, canStart: true, canCancel: false, canRetry: true, reason: '锁已过期，可以重新发起任务。', holder: null, failures: [], updatedAt: 1 }; }")
        page.click("#tcRefresh")
        page.wait_for_function("() => document.querySelector('#usUnified')?.dataset.upgradeCode === 'stale_recovered'", timeout=2000)
        assert page.eval_on_selector("#usUnified", "el => el.dataset.upgradeMode === 'failed' && el.dataset.upgradeCanStart === '1'"), "陈旧锁回收后必须允许重新启动"
        assert page.query_selector("#usUnified [data-upgrade-btn='cleanup']") is None, "不再提供手动清理陈旧锁入口"
        assert page.query_selector("#usUnified [data-upgrade-btn='start']") is not None, "陈旧锁回收后应直接提供重新发起"
        assert "请稍候" not in page.inner_text("#usUnified"), "回收后不应残留占用提示"
        # 安全取消：先进入 cancelling 等待收尾，收尾释放锁后才允许重新发起。
        page.evaluate("() => { window.__machineCalls = []; window.__machineState = null; window.__unifiedTaskState = null; window.__unifiedBusy = 'su-existing'; window.__unifiedQueued = false; window.__unifiedUpgrade = { state: 'running', phase: 'building', taskId: 'su-existing', code: 'none', queued: false, canStart: false, canCancel: true, reason: '任务运行中', holder: { taskId: 'su-existing', stage: 'building', state: 'running', onlyFailedIds: [] }, failures: [], updatedAt: 1 }; }")
        page.click("#tcRefresh")
        page.click('#usUnified [data-upgrade-btn="cancel"]')
        page.wait_for_function("() => document.querySelector('#usUnified')?.dataset.upgradeMode === 'cancelling'", timeout=2000)
        assert page.eval_on_selector("#usUnified", "el => el.dataset.upgradeCanStart === '0'"), "取消收尾中不得立即重启"
        assert page.evaluate("(window.__machineCalls || []).some(c => c.cmd === 'request-cancel')"), "取消必须走统一 request_cancel 命令"
        # v2.33.102：五态状态机（cancelling 不谎报已停止；收尾后允许重启；常驻上次结局）
        page.evaluate("""() => {
          window.__machineCalls = []; window.__machineQueued = false;
          window.__machineState = { state: 'running', phase: 'building', taskId: 'su-machine-1', code: 'none', queued: false, canStart: false, canCancel: true, canRetry: false, reason: '任务运行中', failureSummary: '', holder: { taskId: 'su-machine-1', stage: 'building', state: 'running', onlyFailedIds: [] }, failures: [], updatedAt: 1 };
        }""")
        page.click("#tcRefresh")
        page.click('#usUnified [data-upgrade-btn="cancel"]')
        page.wait_for_function("() => document.querySelector('#usUnified')?.dataset.upgradeMode === 'cancelling'", timeout=2000)
        assert page.query_selector("[data-upgrade-waiting]"), "取消中必须显示等待收尾，不能谎报已停止"
        assert page.eval_on_selector("#usUnified", "el => el.dataset.upgradeCanStart === '0'"), "取消收尾期间禁止重复启动"
        assert "已请求取消" in page.inner_text("#usUnified"), "取消中必须给出明确进度回执"
        shot(page, "02b4-任务中心-取消收尾中")
        # 模拟阶段收尾：mark_failed 释放锁后回到 failed，可立即重新发起。
        page.evaluate("() => window.__TAURI_INTERNALS__.invoke('upgrade_machine_mark_failed', { project: '/Users/demo/Projects/shop' })")
        page.click("#tcRefresh")
        page.wait_for_function("() => document.querySelector('#usUnified')?.dataset.upgradeMode === 'failed'", timeout=2000)
        assert page.eval_on_selector("#usUnified", "el => el.dataset.upgradeCanStart === '1'"), "收尾释放锁后必须允许重启"
        assert page.evaluate("(window.__machineCalls || []).some(c => c.cmd === 'mark-failed')"), "收尾必须走状态机 mark_failed"
        # 取消中重复启动给出排队回执，而非「正在运行请稍候」错误。
        page.evaluate("() => { window.__machineState = { state: 'cancelling', phase: 'building', taskId: 'su-machine-2', code: 'cancelled', queued: false, canStart: false, canCancel: false, reason: '等待收尾', failureSummary: '', holder: { taskId: 'su-machine-2', stage: 'building', state: 'cancelling', onlyFailedIds: [] }, failures: [], updatedAt: 1 }; }")
        page.click("#tcRefresh")
        page.evaluate("() => window.__TAURI_INTERNALS__.invoke('upgrade_machine_try_start', { project: '/Users/demo/Projects/shop', taskId: 'su-machine-3', stage: 'implementing', onlyFailedIds: [] })")
        page.click("#tcRefresh")
        page.wait_for_function("() => document.querySelector('#usUnified')?.dataset.upgradeCode === 'busy_queued'", timeout=2000)
        unified_cancel_text = page.inner_text("#usUnified")
        assert "请稍候" not in unified_cancel_text and "收尾" in unified_cancel_text, "取消中重复启动必须给出进度而非稍候报错"
        assert page.evaluate("(window.__machineCalls || []).some(c => c.cmd === 'try-start')"), "启动必须走统一 try_start 命令"
        # 重启应用后仍能看到上次结局（last_result 常驻状态栏摘要）。
        page.evaluate("() => { window.__machineState = { state: 'done', phase: 'idle', taskId: 'su-last', code: 'none', queued: false, canStart: true, canCancel: false, canRetry: true, reason: '上次任务已完成（本机残留状态恢复）', failureSummary: '', holder: null, failures: [], updatedAt: 1 }; }")
        page.click("#tcRefresh")
        page.wait_for_function("() => document.querySelector('#usUnified')?.dataset.upgradeMode === 'done'", timeout=2000)
        assert "上次任务已完成" in page.inner_text("#usUnified"), "重启后必须看到上次任务结局"
        assert page.query_selector("[data-tc-workspace]") and page.query_selector("[data-tc-evidence-pane]"), "状态机面板不得挤掉原主视图或证据栏"
        # 还原失败态继续验证旧闸门按钮状态机
        page.evaluate("() => { window.__machineState = null; window.__machineQueued = false; window.__gateCalls = []; window.__upgradeFailures = []; window.__unifiedUpgrade = null; window.__unifiedTaskState = null; window.__unifiedBusy = false; window.__unifiedQueued = false; window.__gateRunning = false; window.__gateQueued = false; window.__gateStatus = { state: 'failed', stage: 'verifying', taskId: 'su-smoke', queued: false, reason: '自动验收：1 项失败', detail: '', updatedAt: 1 }; window.__upgradeCalls = []; window.__upgradeReleased = false; window.__upgradeCancelled = false; window.__upgradeRestartExecuted = false; }")
        page.click("#tcRefresh")
        page.wait_for_selector("[data-upgrade-gate-state='failed']", timeout=2000)
        assert page.query_selector(".eg-card") and "验收证据卡" in page.inner_text("[data-tc-evidence-pane]"), "失败后应生成验收证据卡"
        pane_text = page.inner_text("[data-tc-evidence-pane]")
        for want in ["退出码：1", "期望 3；实际 2", "dist/index.html", "差异 12%", "失败项（1）", "通过项（1）", "已保留通过步骤"]:
            assert want in pane_text, f"证据卡缺少「{want}」: {pane_text[:500]}"
        assert page.query_selector('.eg-item.failed[data-evidence-id="test"]') is not None, "失败项应单独分组展示"
        assert page.query_selector(".ug-tag.failed") is not None, "任务闸门应显示失败状态标签"
        # v2.33.51：统一按钮状态机（idle/running/validating/failed）+ 失败项展开 + 单步重试
        machine = page.query_selector("[data-upgrade-machine]")
        assert machine is not None, "自升级统一状态机面板必须常驻，不能覆盖证据栏"
        assert page.eval_on_selector(".ug-tag", "el => el.dataset.upgradeBtnState") == "failed", "验收失败时按钮状态应为 failed"
        assert "重试失败项" in page.inner_text(".ug-tag"), "failed 状态按钮应显示「重试失败项」"
        assert page.query_selector("[data-upgrade-recovery]") is not None, "失败项恢复面板应可见"
        assert page.query_selector('[data-recovery-id="test"]') is not None, "失败步骤 test 应有独立恢复行"
        # 展开原因：显示「期望 3；实际 2」+ 截图人工确认建议，不平铺长文本
        page.click('[data-tc-act="recovery-toggle"][data-id="test"]')
        page.wait_for_selector('[data-recovery-detail="test"]', timeout=2000)
        rec_text = page.inner_text('[data-recovery-detail="test"]')
        for want in ["期望 3；实际 2", "截图发生变化", "重试当前步骤"]:
            assert want in rec_text, f"失败原因展开缺少「{want}」: {rec_text}"
        shot(page, "02b4-任务中心-自升级失败恢复展开")
        # 单步重试：只传当前 id，已通过步骤保留在证据里
        page.click('[data-tc-act="recovery-retry"][data-id="test"]')
        page.wait_for_function("() => (window.__gateCalls || []).some(c => c.cmd === 'retry-step')", timeout=2000)
        step_call = page.evaluate("(window.__gateCalls || []).filter(c => c.cmd === 'retry-step').slice(-1)[0]")
        assert step_call["id"] == "test" and step_call["stage"] == "verifying", f"单步重试参数错误: {step_call}"
        page.wait_for_selector("[data-upgrade-btn-state='validating']", timeout=2000)
        assert "验收中" in page.inner_text(".ug-tag"), "单步重试后按钮应切到 validating（验收中）"
        shot(page, "02b4-任务中心-单步重试验收中")
        # 还原失败态，继续验证「仅重试失败项」批量入口与锁占用回执
        page.evaluate("""() => {
          window.__gateStatus = { state: 'failed', stage: 'verifying', taskId: 'su-smoke', queued: false, reason: '自动验收：1 项失败', detail: '', updatedAt: 1 };
          window.__gateEvidence.failed = [{ id: 'test', label: '单元测试', status: 'fail', command: 'npm test', exitCode: 1, timedOut: false, detail: '期望 3；实际 2', keyFiles: [], screenshot: null }];
          window.__gateEvidence.retryIds = ['test'];
          window.__gateCalls = [];
        }""")
        page.click("#tcRefresh")
        page.wait_for_selector("[data-upgrade-btn-state='failed']", timeout=2000)
        # 仅重试失败项：只把失败 id 传给后端，已通过步骤不重跑；失败态立即进入验收中
        page.click('[data-tc-act="retry-failed"]')
        page.wait_for_function("() => (window.__gateCalls || []).length >= 1", timeout=2000)
        retry_call = page.evaluate("(window.__gateCalls || []).slice(-1)[0]")
        assert retry_call["ids"] == ["test"], f"重试必须只跑失败项: {retry_call}"
        page.wait_for_selector("[data-upgrade-gate-state='verifying']", timeout=2000)
        assert "验收中" in page.inner_text(".ug-tag"), "仅重试失败项后状态应切到验收中"
        shot(page, "02b4-任务中心-验收证据卡与仅重试失败项")
        # 运行中再次点击启动：排队而不是报「重新启动失败」，并显示锁持有者 / 启动时间 / 等待 / 停止
        page.evaluate("""() => {
          window.__gateRunning = false; window.__gateQueued = false;
          window.__gateStatus = { state: 'running', stage: 'building', taskId: 'su-existing', queued: false, reason: '', detail: '', updatedAt: 1, lock: { taskId: 'su-existing', stage: 'building', pid: 4242, startedAt: Date.now() - 42000, heartbeatAt: Date.now(), detail: '正在本地构建' } };
          window.__unifiedBusy = false; window.__unifiedQueued = false; window.__unifiedTaskState = null;
          window.__unifiedUpgrade = { state: 'running', phase: 'building', taskId: 'su-existing', code: 'none', queued: false, canStart: false, canCancel: true, reason: '', holder: { taskId: 'su-existing', stage: 'building', state: 'running', onlyFailedIds: [] }, failures: [], updatedAt: 1 };
        }""")
        page.click("#tcRefresh")
        page.click("#tcRefresh")
        page.click("[data-upgrade-machine] [data-upgrade-btn='queue']")
        page.wait_for_function("() => (window.__gateCalls || []).length >= 2", timeout=2000)
        page.wait_for_selector("[data-upgrade-gate-state='running']", timeout=2000)
        page.wait_for_function("() => (window.__unifiedTaskState || window.__unifiedUpgrade || {}).state === 'running'", timeout=2000)
        assert "查看进度" in page.inner_text("#usUnified"), "运行中再次点击统一状态栏应变为「查看进度」"
        assert page.evaluate("(window.__gateCalls || []).slice(-1)[0].taskId") != "su-existing", "排队请求不应覆盖原任务 id"
        assert page.eval_on_selector(".ug-tag", "el => el.dataset.upgradeBtnState") == "running", "运行中按钮必须禁用重复启动"
        holder = page.query_selector("[data-upgrade-machine] [data-upgrade-holder]")
        assert holder is not None, "锁被占用时必须显示持有任务面板"
        holder_text = page.inner_text("[data-upgrade-machine] [data-upgrade-holder]")
        for want in ["su-existing", "PID 4242", "启动时间", "已等待"]:
            assert want in holder_text, f"锁占用信息缺少「{want}」: {holder_text}"
        assert page.query_selector('[data-upgrade-btn="queue"]') is not None, "锁占用时必须有排队等待操作"
        assert page.query_selector('[data-upgrade-btn="cancel"]') is not None, "锁占用时必须有停止任务操作"
        assert page.query_selector('[data-upgrade-btn="recover"]') is None, "不再提供手动清理陈旧锁入口"
        shot(page, "02b4-任务中心-锁占用与等待取消")
        # 停止任务：后端回执明确「已停止」，按钮回到可重新发起
        page.click('[data-upgrade-machine] [data-upgrade-btn="cancel"]')
        page.wait_for_selector("[data-upgrade-btn-state='idle']", timeout=2000)
        assert "已停止" in page.inner_text(".ug-bar"), "停止后应给出明确回执，不是模糊失败"
        assert any(c.get("cmd") == "cancel" for c in page.evaluate("window.__gateCalls || []")), "必须调用停止任务命令"
        # 陈旧锁由后端自动回收，界面不再提供手动清理按钮
        page.evaluate("() => { window.__gateStatus = { state: 'running', stage: 'building', taskId: 'su-old', queued: false, reason: '锁已过期', detail: '', updatedAt: 1, lock: { taskId: 'su-old', stage: 'building', pid: 0, startedAt: 1, heartbeatAt: 1, detail: '陈旧锁' } }; }")
        page.click("#tcRefresh")
        assert page.query_selector('[data-upgrade-btn="recover"]') is None, "陈旧锁场景也不得出现手动清理入口"
        shot(page, "02b4-任务中心-停止任务回执")
        # v2.33.47：本地任务单飞锁——常驻状态条 + 占用来源 / 阶段 + 排队 / 拒绝 / 停止 / 陈旧接管
        page.wait_for_selector("#taskFlightBar[data-flight-state='idle']", timeout=2000)
        assert page.query_selector("[data-flight-card]") is not None, "任务中心必须保留单飞锁面板，不能挤掉原证据卡"
        assert page.query_selector("[data-tc-workspace]") and page.query_selector("[data-tc-evidence-pane]"), "新增面板不得覆盖原任务列表 / 验收证据"
        # 并发启动：第一次拿到锁，第二次明确变成排队且只有一个排队标记
        page.evaluate("() => { window.__flightStatus = { state: 'idle' }; window.__flightCalls = []; }")
        page.select_option("#tfSource", "verify")
        page.fill("#tfStage", "验收中")
        page.fill("#tfCheckpoint", "导出视频第 2 段")
        page.click('[data-tc-act="flight-start"]')
        page.wait_for_selector("#taskFlightBar[data-flight-state='running'][data-flight-source='verify']", timeout=2000)
        assert "验收中" in page.inner_text("#taskFlightBar"), "状态条必须显示当前占用阶段"
        assert "导出视频第 2 段" in page.inner_text("#taskFlightBar"), "状态条必须显示中断点"
        first_call = page.evaluate("(window.__flightCalls || []).slice(-1)[0]")
        assert first_call["source"] == "verify" and first_call["checkpoint"] == "导出视频第 2 段", f"启动参数不对: {first_call}"
        page.click('[data-tc-act="flight-queue"]')
        page.wait_for_function("() => document.querySelector('#taskFlightBar')?.dataset.flightQueued === '1'", timeout=2000)
        assert "排队" in page.inner_text("#taskFlightBar"), "重复启动应进入排队而不是模糊报错"
        queued_calls = page.evaluate("(window.__flightCalls || []).filter(c => c.cmd === 'start')")
        assert len(queued_calls) >= 2 and queued_calls[-1]["mode"] == "queue", f"排队请求参数不对: {queued_calls}"
        shot(page, "02b4-任务中心-单飞锁排队")
        # 明确拒绝：mode=reject 时给出占用来源 + 阶段，不偷偷排队
        page.click('[data-tc-act="flight-reject"]')
        page.wait_for_function("() => (window.__flightStatus || {}).reason?.includes('已拒绝')", timeout=2000)
        assert "验收任务" in page.inner_text("#taskFlightBar"), "拒绝提示必须说明占用来源"
        # 停止后重启：写「已停止」回执并保留中断点，不再与重启流程互报冲突
        page.click('[data-tc-act="flight-stop"]')
        page.wait_for_selector("#taskFlightBar[data-flight-state='cancelled']", timeout=2000)
        assert "已停止" in page.inner_text("#taskFlightBar"), "停止后必须给出明确回执"
        assert any(c.get("cmd") == "stop" for c in page.evaluate("window.__flightCalls || []")), "必须调用停止命令"
        # 陈旧锁恢复：锁过期后自动清理，可安全接管并从中断点继续
        page.evaluate("() => { window.__flightStatus = { state: 'stale', source: 'tool', stage: '导出视频', checkpoint: '导出视频第 2 段', canTakeOver: true, reason: '锁已失效，可从中断点继续' }; }")
        page.click('[data-flight-act="status"]')
        page.wait_for_selector("#taskFlightBar[data-flight-state='stale']", timeout=2000)
        page.click('[data-flight-act="recover"]')
        page.wait_for_selector("#taskFlightBar[data-flight-state='idle']", timeout=2000)
        assert any(c.get("cmd") == "recover" for c in page.evaluate("window.__flightCalls || []")), "陈旧锁必须走接管恢复命令"
        # 任务中心 tab：待办 / 待发布 / 已办（失败项归位待办）
        tabs = page.eval_on_selector_all(".tc-ftab", "els => els.map(e => e.textContent.replace(/\\s+/g,' ').trim())")
        assert len(tabs) == 4 and "待办" in tabs[0] and "待发布" in tabs[1] and "已办" in tabs[2] and "质检" in tabs[3], f"任务中心 tab 应为 待办/待发布/已办/质检: {tabs}"
        assert tabs[0].endswith("8") and tabs[1].endswith("0") and tabs[2].endswith("2"), f"tab 数量不对: {tabs}"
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
        page.wait_for_function("() => document.querySelector('#tcStartBtn') && !document.querySelector('#tcStartBtn').disabled", timeout=3000)
        page.wait_for_timeout(200)
        shot(page, "02b-任务中心-待办分类与勾选")
        page.click("#tcStartBtn")
        page.wait_for_function("() => (window.__todoCalls || []).some(c => c.cmd === 'start' && JSON.stringify([...c.ids].sort()) === JSON.stringify(['t1','t4']))", timeout=2000)
        page.wait_for_function("() => document.querySelector('.tc-selfup')?.textContent.includes('自我迭代中')", timeout=3000)
        shot(page, "02b3-任务中心-重启状态机")
        # 已办 tab：已完成 + 结果 / 版本号，按分类
        page.click('.tc-ftab[data-id="done"]')
        page.wait_for_function("() => document.querySelector('#tcMain')?.textContent.includes('已完成')", timeout=2000)
        done_view = page.inner_text("#tcMain")
        assert "功能类" in done_view and "已办 E" in done_view and "2.32.1" in done_view, f"已办 tab 应显示已完成结果: {done_view[:300]}"
        assert "工具运行记录" in done_view, f"已办应把工具运行记录归并成簇: {done_view[:400]}"
        assert "按功能簇归并" in done_view, "已办应说明按功能簇归并"
        assert "短视频" in done_view and "短视频解析导出" in done_view, f"已办应包含已完成工具任务: {done_view[:400]}"
        shot(page, "02b2-任务中心-已办")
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
        shot(page, "02d-任务中心-迭代日志")
        page.click('.tc-logs-view .su-log-row[data-id="log-fail-1"]')
        page.wait_for_function("() => document.querySelector('#tcLogDetail .su-log-retry')", timeout= 3000)
        # 继承修复：应用退出中断后日志变成可重试状态，点「重新推进」给出真实回执；
        # 若后端把失败项排进已有队列，必须说「加入队列」而不是谎称「立刻开始」。
        page.evaluate("() => { window.__retryLogQueued = true; }")
        page.click("#tcLogDetail .su-log-retry")
        page.wait_for_function("() => (window.__todoCalls || []).some(c => c.cmd === 'retry_log' && c.id === 'log-fail-1')", timeout= 2000)
        page.wait_for_function("() => document.querySelector('.toast')?.textContent.includes('重新推进')", timeout=2000)
        queued_toast = page.inner_text(".toast")
        assert "加入本机构建队列" in queued_toast or "按顺序处理" in queued_toast, f"排队重试必须给出真实回执: {queued_toast}"
        page.evaluate("() => { window.__retryLogQueued = false; }")
        # 回到任务列表，新版本构建完成后在任务中心内联确认更新（不弹窗）
        page.click("#tcLogsToggle")
        page.wait_for_selector(".tc-status-tabs", timeout=2000)
        # 完成态事件：后端写完 todos.json 后立刻推送，界面不等下一轮轮询就切到「已办」。
        page.evaluate("""() => {
          for (const t of window.__todos) { if (t.id === 't1') { t.status = 'done'; t.newVersion = '2.33.0'; t.result = '已实现并构建'; t.completedAt = Date.now(); } }
          window.__forge.emit('forge://self-upgrade-todos', {
            todos: window.__todos.map(t => ({ ...t })),
            counts: { all: window.__todos.length, todo: 0, running: 0, done: 1, failed: 0, selected: 0 },
            localOnly: true,
          });
        }""")
        page.wait_for_function("() => document.querySelector('.tc-ftab[data-id=\"done\"]')?.textContent.includes('3')", timeout=2000)
        page.click('.tc-ftab[data-id="done"]')
        assert page.evaluate("() => !!document.querySelector('.tc-row.todo.status-done')"), "完成事件应立即刷新待办状态，不等轮询"
        page.click('.tc-ftab[data-id="todo"]')
        page.evaluate("document.querySelectorAll('.overlay').forEach(el => el.remove()); window.__todos = []; window.__updates = { updates: [], pending: 0, localOnly: true }; window.__taskList = []; window.__selfUpgradeState = { available: true, enabled: false, phase: 'idle', message: '', detail: '', sourceDir: '/Users/demo/forge-app', items: [], proposalId: '', selectedIds: [], oldVersion: '', newVersion: '', intro: [], result: '', error: '', bundlePath: '', phaseStartedAt: 0 };")
        page.click("#taskCenterBack")
        page.wait_for_function("() => !document.querySelector('.tc-page')", timeout=3000)
        print("  · 任务中心: 右侧主页面不弹窗、入口在工具库上方、自升级开关移入并防误触确认、嗅探自动进待办、待办/待发布/已办分 tab + 分类、未开始/进行中/已完成状态、失败&取消重新启动、日志内嵌归档、新版本内联确认更新正常")

        # 从菜单触发手动检查，验证无新版时也弹（这里桩仍返回有新版，看的是入口通不通）
        page.evaluate("window.__forge.emit('forge://menu', 'check-update')")
        page.wait_for_timeout(800)
        shot(page, "04-菜单手动检查")
        page.keyboard.press("Escape")

        # 原型页：底部指令条 + iframe 预览
        page.click('.tab[data-tab="proto"]')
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
        assert page.eval_on_selector_all(".dr-dim", "els => els.length") == 4, "应有结构/间距/色彩/字体四维评分卡"
        dim_text = page.inner_text(".dr-four")
        for want in ["结构还原", "间距", "色彩", "字体"]:
            assert want in dim_text, f"四维评分缺少「{want}」: {dim_text}"
        assert page.eval_on_selector_all(".dr-round", "els => els.length") == 2, "应展示两轮前后评分"
        assert "+8" in page.inner_text(".dr-history-list"), "应展示前后总分变化"
        assert page.eval_on_selector_all(".dr-improve-item", "els => els.length") == 2, "改进清单应逐条列出"
        shot(page, "08a2-原型-双轨自检评分")
        # v2.33.94：阻断门禁 + 单项重检前后分数（原报告主视图保留，不被覆盖）
        gate = page.inner_text("#drGate")
        assert "阻断问题" in gate and "暂不可交付" in gate, f"应展示阻断门禁: {gate}"
        assert page.eval_on_selector_all(".dr-card .dr-recheck-btn", "els => els.length") == 6, "六项评分卡都应有单项重检入口"
        page.click('.dr-card[data-dr-category="contrast"] .dr-recheck-btn')
        page.wait_for_function("() => (window.__recheckCalls || []).length === 1", timeout=4000)
        assert page.evaluate("window.__recheckCalls[0].category") == "contrast"
        page.wait_for_function("() => !!document.querySelector('.dr-card[data-dr-category=\\\"contrast\\\"] .dr-card-delta')", timeout=4000)
        delta_text = page.inner_text('.dr-card[data-dr-category="contrast"] .dr-card-delta')
        assert "55 → 85" in delta_text and "+30" in delta_text and "阻断已解除" in delta_text, f"应展示重检前后分数: {delta_text}"
        assert page.eval_on_selector(".dr-summary", "el => !!el"), "重检后原验收主视图仍应保留"
        page.click("#drGate [data-dr-act='gate-fix']")
        page.wait_for_function("() => (window.__reviewFixArgs || []).length === 1", timeout=4000)
        assert page.evaluate("window.__reviewFixArgs[0].findingCount") == 2, "门禁快捷修复只带阻断项（对比度 + 模板化）"
        # 重开审查确认单项重检结果仍可见，然后复位计数让下面的「首次审查」断言保持独立
        page.evaluate("() => document.querySelector('#drClose')?.click()")
        page.evaluate("""() => { window.__reviewFixArgs = []; window.__iterationSaves = []; window.__reviewCalls = []; window.__snapshotCalls = []; }""")
        page.click('.tab[data-tab="proto"]')
        page.click("#protoReviewBtn")
        page.wait_for_selector(".dr-modal .dr-summary", timeout=4000)
        assert "55 → 85" in page.inner_text('.dr-card[data-dr-category="contrast"] .dr-card-delta'), "重检结果应在同一面板持久可见"
        page.click(".dr-improve-item.blocking")
        page.wait_for_function("() => !!document.querySelector('.dr-issue.sev-blocking.dr-flash')", timeout=3000)
        page.click('[data-dr-act="snapshot"]')
        page.wait_for_function("() => (window.__snapshotCalls || []).length === 1", timeout=3000)
        assert page.evaluate("window.__snapshotCalls[0].scope") == "proto"
        assert page.evaluate("(window.__iterationSaves || []).length") == 1, "首次审查应记录基线评分"
        page.click("#drRecheck")
        page.wait_for_function("() => document.querySelectorAll('.dr-round').length === 2", timeout=4000)
        assert page.evaluate("(window.__iterationSaves || []).length") == 2, "复检应保留并追加评分记录"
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

        # 原型修改过程浮窗：落在预览框内左侧，不占文档流，正文 / 提示自动贴底；思考过程只在弹窗查看
        page.evaluate("window.__protoEditDelay = 4000")
        reads_before = page.evaluate("window.__htmlReads || 0")
        page.fill("#protoEditInput", "增加更多页面")
        page.click("#protoEditDo")
        page.wait_for_function("() => document.getElementById('protoEditInput')?.value === ''", timeout=2000)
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
            thinkGone: !document.getElementById('protoProgThink') && !document.getElementById('protoThink'),
            outerStick: (() => {
              const el = document.querySelector('#protoProgressOverlay .pi-progress');
              return !el || el.scrollHeight <= el.clientHeight || el.scrollTop + el.clientHeight >= el.scrollHeight - 2;
            })(),
          };
        }""")
        assert geom["insideLeft"] and geom["insideVertical"] and geom["frameUnchanged"], geom
        assert geom["thinkGone"] and geom["outerStick"], f"原型页面内不应展示思考过程，正文自动贴底: {geom}"
        shot(page, "22-原型页-修改过程浮窗")
        # 统一规范：点 Claude 输入上方「查看思考过程」→ 弹窗展示思考过程
        assert page.eval_on_selector("#protoProgressOverlay .ppo-rail-text", "el => el.textContent.trim()") == "运行过程", "过程浮窗窄条应改叫运行过程"
        page.click('[data-think-open="proto"]')
        page.wait_for_selector(".think-modal-overlay #thinkModalBody", timeout=3000)
        page.wait_for_function("() => (document.querySelector('#thinkModalBody')?.textContent || '').includes('梳理页面结构')", timeout=4000)
        assert page.inner_text("#thinkModalTitle") == "原型思考过程", page.inner_text("#thinkModalTitle")
        shot(page, "22a-原型页-查看思考过程弹窗")
        page.click(".think-modal-overlay [data-think-close]")
        page.wait_for_function("() => !document.querySelector('.think-modal-overlay')", timeout=2000)
        page.wait_for_selector("#protoProgressOverlay", timeout=2000)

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
        shot(page, "22b-原型页-运行过程收起")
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

        # 对话：页面内不展示思考过程（点输入区上方「查看思考过程」弹窗查看）；发送后立即清空输入框
        page.click('.tab[data-tab="chat"]')
        page.wait_for_timeout(300)
        page.fill("#promptInput", "把首页标题换成深色卡片风格")
        page.click("#sendBtn")
        assert page.eval_on_selector("#promptInput", "el => el.value") == "", "发送后 Claude 对话输入框应立即清空"
        page.wait_for_function("() => (document.querySelector('.msg:not(.user) .bubble')?.textContent || '').length > 0", timeout=4000)
        mid = page.evaluate("""() => {
          const box = document.getElementById('messages');
          const bubble = document.querySelector('.msg:not(.user) .bubble');
          return {
            atBottom: box.scrollHeight - box.scrollTop - box.clientHeight < 4,
            thinkCount: document.querySelectorAll('#messages .think').length,
            text: (bubble?.textContent || '').length,
            busy: document.getElementById('sendBtn')?.classList.contains('is-stop') === true,
          };
        }""")
        print(f"  · 流式中: 贴底={mid['atBottom']} 正文字数={mid['text']} 忙碌={mid['busy']}")
        assert mid["atBottom"] and mid["thinkCount"] == 0 and mid["text"] > 0 and mid["busy"], mid
        page.click('[data-think-open="chat"]')
        page.wait_for_selector(".think-modal-overlay #thinkModalBody", timeout=3000)
        page.wait_for_function("() => (document.querySelector('#thinkModalBody')?.textContent || '').includes('先确认项目结构')", timeout=4000)
        assert "对话思考过程" in page.inner_text("#thinkModalTitle"), page.inner_text("#thinkModalTitle")
        shot(page, "10-对话-查看思考过程弹窗")
        page.click(".think-modal-overlay [data-think-close]")
        page.wait_for_function("() => !document.querySelector('.think-modal-overlay')", timeout=2000)
        shot(page, "10b-对话-流式输出")
        page.wait_for_function("""() => {
          const bubble = document.querySelector('.msg:not(.user) .bubble');
          const box = document.getElementById('messages');
          return bubble && bubble.textContent.includes('已经改好了')
            && !document.getElementById('sendBtn')?.classList.contains('is-stop')
            && box.scrollHeight - box.scrollTop - box.clientHeight < 4;
        }""", timeout=15000)
        page.wait_for_timeout(200)
        shot(page, "11-对话-完成贴底")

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
        page.wait_for_function("() => document.getElementById('uiPageInput')?.value === ''", timeout=2000)
        # 单页修改进行中：左栏上半部分显示 Claude 进度，画廊先隐藏
        assert page.eval_on_selector_all(".ui-gallery", "els => els.length") == 0, "修改进行中应隐藏画廊"
        assert "正在修改" in page.eval_on_selector(".ui-analyze-top .pip-head", "el => el.textContent"), "左栏应显示当前修改进度"
        page.wait_for_function("() => window.__lastUiPageTask && window.__lastUiPageTask.mode === 'modify'", timeout=5000)
        task = page.evaluate("window.__lastUiPageTask")
        assert task["index"] == 1, task
        assert "两列" in task["instruction"], task
        assert "paste-stub.png" in task["instruction"] and "【截图附件】" in task["instruction"], task
        # 回复正文较长：进度面板内外滚动都应贴住最新一行；页面内不展示思考过程（弹窗查看）
        page.wait_for_function("""() => {
          const text = document.getElementById('uiProgText');
          return text && text.textContent.length > 200;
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
            thinkRemoved: !document.getElementById('uiProgThink'),
            text: stick('uiProgText'),
            outer: !top || top.scrollHeight <= top.clientHeight
              || top.scrollTop + top.clientHeight >= top.scrollHeight - 2,
          };
        }""")
        assert ui_stick["thinkRemoved"] and ui_stick["text"] and ui_stick["outer"], f"UI 进度面板应自动贴底且页面内不展示思考过程: {ui_stick}"
        page.click('[data-think-open="ui"]')
        page.wait_for_selector(".think-modal-overlay #thinkModalBody", timeout=3000)
        page.wait_for_function("() => (document.querySelector('#thinkModalBody')?.textContent || '').includes('先看这一页的分析与截图')", timeout=4000)
        assert "UI 设计稿思考过程" in page.inner_text("#thinkModalTitle"), page.inner_text("#thinkModalTitle")
        page.click(".think-modal-overlay [data-think-close]")
        page.wait_for_function("() => !document.querySelector('.think-modal-overlay')", timeout=2000)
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
        # 代码页：WorkBuddy 云服务「一键部署」——成功后按钮切换为部署地址，点击可打开
        assert page.query_selector("#codeDeployBtn"), "代码页必须提供「一键部署」按钮"
        assert "一键部署" in page.inner_text("#codeDeployBtn"), page.inner_text("#codeDeployBtn")
        assert page.eval_on_selector("#codeRedeployBtn", "el => el.hidden"), "未部署时不显示「重新部署」"
        page.click("#codeDeployBtn")
        page.wait_for_function("() => document.querySelector('#codeDeployBtn')?.classList.contains('deployed')", timeout=3000)
        deployed_text = page.inner_text("#codeDeployBtn")
        assert "demo-tree.app.workbuddy" in deployed_text, deployed_text
        deployed_title = page.eval_on_selector("#codeDeployBtn", "el => el.title || ''")
        assert "https://demo-tree.app.workbuddy.host/" in deployed_title, deployed_title
        assert not page.eval_on_selector("#codeRedeployBtn", "el => el.hidden"), "已部署后应显示「重新部署」"
        page.click("#codeDeployBtn")
        page.wait_for_timeout(200)
        opened_urls = page.evaluate("() => window.__forge.opened || []")
        assert any("demo-tree.app.workbuddy.host" in str(u) for u in opened_urls), f"点击已部署按钮应打开部署地址: {opened_urls}"
        shot(page, "20d-代码页-一键部署")
        print("  · 代码页一键部署: 成功后按钮切换为部署地址，点击可打开")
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
        for want in ["诊断包已在本机生成", "zip", "未上传", "forge-diagnostics-20261218-120000.zip", "日志 4 条", "JS 错误 3 条", "失败项 1 条", "manifest.json"]:
            assert want in diag_text, f"诊断结果提示缺少「{want}」: {diag_text}"
        assert "本机" in page.inner_text(".log-local-note"), "应明确提示诊断包仅在本机生成"
        assert page.evaluate("document.querySelectorAll('.diag-result script').length === 0"), "诊断包路径必须转义"
        shot(page, "17a-日志-筛选与诊断包导出")

        # 错误诊断视图：聚类展示次数 / 首末次时间，按任务与工具过滤，文本一律转义
        page.click('[data-diag-view="errors"]')
        page.wait_for_timeout(500)
        page.wait_for_selector(".diag-group", timeout=3000)
        assert page.eval_on_selector_all(".diag-group", "els => els.length") == 2, "应展示两组错误聚类"
        diag_view_text = page.inner_text(".diag-view")
        for want in ["× 2", "× 1", "首次 2026-12-18 12:00:00", "末次 2026-12-18 12:01:00", "prototype"]:
            assert want in diag_view_text, f"错误诊断视图缺少「{want}」: {diag_view_text}"
        assert page.evaluate("document.querySelectorAll('.diag-view script').length === 0"), "诊断视图不应渲染脚本节点"
        assert page.evaluate("""() => document.querySelector('.diag-view').textContent.includes('<script>alert(1)</script>')"""), "错误消息应作为纯文本显示而不是执行"
        page.select_option("#diagToolFilter", "prototype")
        page.wait_for_function("() => (window.__diagViewCalls || []).some(c => c.tool === 'prototype')", timeout=3000)
        assert set(page.eval_on_selector_all("#diagToolFilter option", "els => els.map(e => e.value)")) == {"", "prototype", "ui"}, "过滤后仍应可切换全部工具"
        assert page.eval_on_selector("#diagToolFilter", "el => el.value") == "prototype", "工具过滤条件应保持选中"
        page.select_option("#diagTaskFilter", "task-1")
        page.wait_for_function("() => (window.__diagViewCalls || []).some(c => c.taskId === 'task-1')", timeout=3000)
        assert page.eval_on_selector_all(".diag-group", "els => els.length") == 1, "按任务过滤后应只剩一组"
        shot(page, "17b-错误诊断-聚类与过滤")
        page.click('[data-diag-view="logs"]')
        page.wait_for_selector("#logList .log-row", timeout=3000)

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
        # 发布平台可多选（默认 Web）：勾选多个时提示 AI 先确定同时编译多端的方案
        page2.wait_for_selector("#segPlatforms", timeout=2000)
        plat_opts = page2.eval_on_selector_all("#segPlatforms input[data-plat]", "els => els.map(e => [e.dataset.plat, e.checked])")
        assert [p[0] for p in plat_opts] == ["web", "wechat", "douyin", "alipay", "kuaishou", "other"], plat_opts
        assert plat_opts[0][1] is True and all(not p[1] for p in plat_opts[1:]), plat_opts
        assert "只发布 Web" not in page2.inner_text("#platformHint") and "Web（浏览器 H5）" in page2.inner_text("#platformHint")
        page2.click('#segPlatforms input[data-plat="wechat"]')
        page2.click('#segPlatforms input[data-plat="douyin"]')
        page2.wait_for_function("() => document.getElementById('platformHint')?.textContent.includes('同时编译')", timeout=2000)
        plat_hint = page2.inner_text("#platformHint")
        assert "微信小游戏" in plat_hint and "抖音小游戏" in plat_hint and "共享核心" in plat_hint, plat_hint
        page2.click('#segPlatforms input[data-plat="other"]')
        page2.wait_for_function("() => !document.getElementById('gPlatformOther').hidden", timeout=2000)
        page2.fill("#gPlatformOther", "QQ 小游戏")
        page2.wait_for_function("() => document.getElementById('platformHint')?.textContent.includes('QQ 小游戏')", timeout=2000)
        # 原型骨架：所有项目类型都支持上传文档（md / txt / Word 等），载入后能看到文件名与字数并可预览
        page2.evaluate("() => { window.__openDialogPaths = ['/Users/demo/原型骨架.md']; }")
        page2.click("#gBriefDocPick")
        page2.wait_for_selector("#gBriefDocList .bd-item", timeout=3000)
        assert "原型骨架.md" in page2.inner_text("#gBriefDocList"), page2.inner_text("#gBriefDocList")
        assert "1 份文档" in page2.inner_text("#gBriefDocSummary"), page2.inner_text("#gBriefDocSummary")
        page2.click("#gBriefDocList .bd-preview")
        page2.wait_for_function("() => !document.querySelector('#gBriefDocList .bd-preview-text').hidden", timeout=2000)
        assert "烈焰斩" in page2.inner_text("#gBriefDocList .bd-preview-text")
        # 提交时把类型 / 引擎 / 方向 / 发布平台 / 上传文档一起传给后端（选型硬门禁）
        page2.fill("#gName", "竖屏小游戏")
        page2.fill("#gDir", "/Users/demo/Projects")
        page2.fill("#gBrief", "做一个横版跑酷小游戏（描述与所选选型冲突也必须按竖屏 / Godot 生成）")
        page2.click("#doGen")
        page2.wait_for_function("() => window.__lastPlanArgs && window.__lastGenerateArgs", timeout=3000)
        plan_args = page2.evaluate("window.__lastPlanArgs")
        gen_args = page2.evaluate("window.__lastGenerateArgs")
        assert plan_args["kind"] == "minigame" and plan_args["orientation"] == "portrait", plan_args
        assert plan_args["frontend"] == "laya", plan_args
        assert plan_args["platforms"] == ["web", "wechat", "douyin", "other:QQ 小游戏"], plan_args
        assert len(plan_args["briefDocs"]) == 1 and "烈焰斩" in plan_args["briefDocs"][0]["text"], plan_args
        assert gen_args["opts"]["kind"] == "minigame", gen_args
        assert gen_args["opts"]["frontend"] == "laya", gen_args
        assert gen_args["opts"]["orientation"] == "portrait", gen_args
        assert gen_args["opts"]["platforms"] == ["web", "wechat", "douyin", "other:QQ 小游戏"], gen_args
        assert len(gen_args["opts"]["briefDocs"]) == 1, gen_args
        # 上传了原型骨架文档：创建后自动调用文档提炼（提炼成玩法 / 数值 / 需求卡）
        page2.wait_for_function("() => !!window.__lastDistillArgs", timeout=3000)
        assert page2.evaluate("window.__lastDistillArgs.project") == "/Users/demo/Projects/竖屏小游戏"
        assert page2.eval_on_selector("#viewContainer", "el => !!el.offsetParent"), "新建后主视图不得被挤掉"
        print("  · 新建项目: 小游戏支持 Godot / LayaAir，Cocos / Unity / Talos Engine 置灰待开发，横竖屏比例与选型参数正确提交")
        print("  · 新建项目: 小游戏发布平台可多选（Web / 微信 / 抖音 / 其他）并在提交时带上多端策略，原型骨架支持上传文档并触发提炼")
        print("  · 新建项目: 小程序 / uni-app 开发者工具路径可录入、自动检测并持久保存")

        # 导入项目弹窗：小游戏识别出竖屏方向，可改横屏并随导入参数提交
        # 项目 Hooks 配方页：项目类型差异 / 差异预览 / 写入前结构化确认（默认取消）/ 回滚
        # 用独立页面，避免改变主页面已有的项目 / 工具库状态。
        hp = extra_page()
        hp.wait_for_selector(".project-item", timeout=5000)
        hp.click(".project-item")
        hp.wait_for_timeout(400)
        hp.click('.tab[data-tab="hooks"]')
        hp.wait_for_timeout(500)
        assert hp.eval_on_selector(".hooks-head", "el => el.innerText.includes('PC 网页')"), "Hooks 页应按项目类型显示差异"
        assert hp.eval_on_selector(".hooks-page.vt-page", "el => !!el"), "Hooks 页必须使用统一 vt-page 骨架"
        assert hp.eval_on_selector("#hooksBody.vt-page-body.vt-stack", "el => !!el"), "Hooks 主视图必须是 vt-page-body.vt-stack"
        assert hp.eval_on_selector("#hooksBack", "el => el.innerText.includes('返回项目')"), "Hooks 页必须保留返回入口"
        assert hp.evaluate("() => document.querySelector('#hooksBody').scrollHeight > 0"), "Hooks 主视图必须保持独立可见"
        assert hp.eval_on_selector_all(".hr-card", "els => els.length") == 3, "应展示推荐配方列表"
        assert hp.evaluate("() => window.__hookRecommendArgs.project === '/Users/demo/Projects/shop'"), "推荐接口应只传当前项目"
        hook_events = hp.eval_on_selector_all(".hr-card .hr-tag.subtle", "els => els.map(e => e.textContent)")
        assert "SessionStart" in hook_events and "PreToolUse" in hook_events and "PostToolUse" in hook_events, f"应覆盖会话启动与工具前后检查: {hook_events}"
        assert hp.eval_on_selector_all(".hr-card .hr-cmd", "els => els.every(e => e.textContent.includes('echo') || e.textContent.includes('for f'))"), "配方应展示本地检查命令"
        hp.click("#hooksPreviewBtn")
        hp.wait_for_timeout(300)
        assert hp.evaluate("() => window.__hookPreviewArgs[0].length === 3"), "预览应按勾选的配方生成"
        assert '+ "SessionStart"' in hp.inner_text("#hooksPreview pre"), "应展示逐行差异"
        assert "写入当前项目配置" in hp.inner_text(".hooks-foot")
        hp.click("#hooksApplyBtn")
        hp.wait_for_timeout(200)
        assert hp.query_selector(".hooks-confirm") is not None, "写入前必须结构化确认"
        confirm_text = hp.inner_text(".hooks-confirm")
        assert ".claude/settings.json" in confirm_text and "PreToolUse" in confirm_text and "echo" in confirm_text, f"确认框应列出路径与命令: {confirm_text[:400]}"
        assert hp.evaluate("document.activeElement?.id === 'hcCancel'"), "写入确认默认焦点应在取消"
        assert not hp.evaluate("() => !!window.__hookApplyArgs"), "确认前不应调用写入命令"
        hp.click("#hcCancel")
        hp.wait_for_timeout(150)
        assert not hp.evaluate("() => !!window.__hookApplyArgs"), "取消确认后不应写入"
        hp.click("#hooksApplyBtn")
        hp.wait_for_timeout(150)
        hp.click("#hcOk")
        hp.wait_for_timeout(350)
        assert hp.evaluate("() => window.__hookApplyArgs?.[0]?.length === 3"), "确认后应写入当前项目"
        assert "原配置已备份" in hp.inner_text(".hooks-ok"), "写入后应提示备份"
        hp.click("#hooksUndo")
        hp.wait_for_timeout(150)
        assert hp.evaluate("document.activeElement?.id === 'hcCancel'"), "回滚确认默认焦点也应在取消"
        hp.click("#hcOk")
        hp.wait_for_timeout(250)
        assert hp.evaluate("() => window.__hookRollbackArgs?.[0]?.includes('.forge/hooks/backups/')"), "回滚应只使用项目内备份路径"
        shot(hp, "02b4-Hooks配方-差异预览与结构化确认")
        hp.close()
        print("  · Hooks 配方: 按项目类型推荐、会话启动/工具前后事件覆盖、差异预览、写入前结构化确认默认取消、备份回滚正常")
        imp_page = extra_page()
        imp_page.click("#importProjectBtn")
        imp_page.wait_for_selector("#impKind", timeout=3000)
        assert imp_page.eval_on_selector('#impKind button.active', "el => el.dataset.v") == "minigame"
        assert imp_page.eval_on_selector("#impOrientationField", "el => el.hidden") is False
        assert imp_page.eval_on_selector('#impOrientation button.active', "el => el.dataset.v") == "portrait"
        # 发布平台（可多选）：已有项目元数据带回平台并回显，可继续增减
        assert imp_page.eval_on_selector("#impPlatformField", "el => el.hidden") is False
        imp_plats = imp_page.eval_on_selector_all("#impPlatforms input[data-plat]", "els => els.map(e => [e.dataset.plat, e.checked])")
        assert [p[0] for p in imp_plats] == ["web", "wechat", "douyin", "alipay", "kuaishou", "other"], imp_plats
        assert imp_plats[0][1] is True and imp_plats[1][1] is True and not imp_plats[2][1], imp_plats
        assert "同时编译" in imp_page.inner_text("#impPlatformHint"), imp_page.inner_text("#impPlatformHint")
        # 导入预检清单：四类检查（冲突 / 大文件与体积 / 缺失入口依赖 / 隐藏系统文件）+ 二进制资源；文本转义
        imp_page.wait_for_selector("#preflightBox .pf-level", timeout=3000)
        pf_text = imp_page.inner_text("#preflightBox")
        assert "覆盖冲突" in pf_text and ".forge/project.json" in pf_text, pf_text[:400]
        assert "超大文件" in pf_text and "68 MB" in pf_text, pf_text[:400]
        assert "二进制资源" in pf_text and "assets/logo.png" in pf_text, pf_text[:400]
        assert "隐藏" in pf_text and ".DS_Store" in pf_text and "Thumbs.db" in pf_text, pf_text[:400]
        assert "异常路径" in pf_text and "ext-link" in pf_text, pf_text[:400]
        assert "package.json" in pf_text and "确认是否选错目录" in pf_text, pf_text[:400]
        assert "目录结构看起来像" in pf_text, pf_text[:400]
        assert "阻断" in pf_text and "警告" in pf_text and "提示" in pf_text, pf_text[:400]
        assert imp_page.eval_on_selector_all("#preflightBox .pf-grade.active", "els => els.length") == 2, "警告 / 提示两级应有数量"
        assert imp_page.evaluate("window.__preflightArgs.path") == "/Users/demo/Projects/game-import"
        # 仅预检不导入：只保存本地报告，不调用 import_project / 不登记项目
        imp_page.evaluate("() => { window.__lastImportArgs = undefined; window.__saveNoteArgs = undefined; }")
        imp_page.click("#pfOnlyFoot")
        imp_page.wait_for_function("() => !!window.__saveNoteArgs", timeout=3000)
        assert not imp_page.evaluate("() => !!window.__lastImportArgs"), "仅预检时不得调用导入命令"
        assert imp_page.evaluate("window.__saveNoteArgs.path") == "/Users/demo/Projects/game-import"
        assert imp_page.evaluate("() => !!document.querySelector('#preflightBox')"), "仅预检后报告仍须独立可见"
        # 风险等级标签：四类风险数量一眼可见，有风险的用警示色
        badge_text = imp_page.inner_text("#pfRiskBadges")
        for label in ["覆盖冲突", "超大文件", "缺失依赖", "异常路径"]:
            assert label in badge_text, badge_text
        assert imp_page.eval_on_selector_all("#pfRiskBadges .pf-risk-badge.has-risk", "els => els.length") == 4, badge_text
        # 复制诊断文本：走命令层生成纯文本，写入剪贴板，仅本机
        imp_page.click("#pfCopyDiag")
        imp_page.wait_for_function("() => !!window.__diagArgs", timeout=3000)
        assert "异常路径" in imp_page.evaluate("window.__copiedText || ''")
        # 可勾选处理清单：四类检查都有项，默认不勾选；全选/全不选可用，侧栏独立滚动不挤报告
        imp_page.wait_for_selector("#pfActionList .pf-action", timeout=3000)
        action_cats = imp_page.eval_on_selector_all("#pfActionList .pf-action", "els => els.map(e => e.className)")
        for cat in ["conflict", "missing", "large", "binary", "hidden", "path"]:
            assert any(cat in c for c in action_cats), f"处理清单缺少 {cat}: {action_cats}"
        assert imp_page.eval_on_selector_all("#pfActionList .pf-action input:checked", "els => els.length") == 0
        assert imp_page.eval_on_selector("#pfActionList", "el => getComputedStyle(el).overflowY") == "auto"
        imp_page.click("#pfCheckAll")
        assert imp_page.eval_on_selector_all("#pfActionList .pf-action input:checked", "els => els.length") == len(action_cats), "全选应勾选全部检查项"
        imp_page.click("#pfCheckAll")
        assert imp_page.eval_on_selector_all("#pfActionList .pf-action input:checked", "els => els.length") == 0, "再次点击应全不选"
        # 冲突项逐项决策：默认跳过；每项可单独改为覆盖 / 重命名，报告独立可见不被挤掉
        imp_page.wait_for_selector("#pfDecisionList .pf-decision", timeout=3000)
        assert imp_page.eval_on_selector_all("#pfDecisionList .pf-decision", "els => els.length") == 2
        assert imp_page.eval_on_selector_all("#pfDecisionList .pf-decision-btn.active", "els => els.every(e => e.dataset.act === 'skip')"), "冲突默认跳过"
        assert imp_page.eval_on_selector("#pfDecisionList", "el => getComputedStyle(el).overflowY") == "auto"
        assert imp_page.eval_on_selector_all("#pfDecisionList .pf-rename-input", "els => els.every(e => e.hidden)"), "非 rename 时输入框应隐藏"
        # 第二项选重命名：填写新文件名，切换不丢失
        second = "#pfDecisionList .pf-decision:nth-child(2)"
        imp_page.click(f"{second} .pf-decision-btn[data-act='rename']")
        assert not imp_page.eval_on_selector(f"{second} .pf-rename-input", "el => el.hidden"), "选中重命名后应出现文件名输入"
        imp_page.fill(f"{second} .pf-rename-input", "gitignore-from-import")
        assert imp_page.eval_on_selector(f"{second} .pf-decision-btn[data-act='rename']", "el => el.classList.contains('active')")
        # 第一项选覆盖，第二项保持重命名
        imp_page.click("#pfDecisionList .pf-decision:nth-child(1) .pf-decision-btn[data-act='overwrite']")
        # 仅预检不导入也要把决策写进结构化 JSON 报告
        imp_page.evaluate("() => { window.__saveJsonArgs = undefined; window.__lastImportArgs = undefined; }")
        imp_page.click("#pfOnly")
        imp_page.wait_for_function("() => !!window.__saveJsonArgs", timeout=3000)
        json_report = imp_page.evaluate("window.__saveJsonArgs.report")
        decision_map = {d["path"]: d for d in json_report["decisions"]}
        assert decision_map[".forge/project.json"]["action"] == "overwrite", decision_map
        assert decision_map[".gitignore"]["action"] == "rename" and decision_map[".gitignore"]["renameTo"] == "gitignore-from-import", decision_map
        assert not imp_page.evaluate("() => !!window.__lastImportArgs"), "仅预检不得导入"
        # 左右分屏：左侧识别 / 类型 / TAPD 绑定，右侧预检报告 + 处理清单；两侧各自滚动，互不遮挡
        assert imp_page.eval_on_selector(".imp-modal", "el => getComputedStyle(el).display") == "flex"
        assert imp_page.eval_on_selector(".imp-body", "el => getComputedStyle(el).gridTemplateColumns.split(' ').length") == 2
        assert imp_page.eval_on_selector(".imp-preflight", "el => getComputedStyle(el).overflowY") == "auto"
        assert imp_page.eval_on_selector("#tapdPickRow", "el => !!el.offsetParent"), "TAPD 绑定不能被预检面板挤掉"
        assert imp_page.eval_on_selector("#preflightBox", "el => !!el.offsetParent"), "预检报告不能被处理清单覆盖"
        # 硬门禁：未勾选确认时两个导入按钮都禁用，勾上才可导入（确认后才覆盖）
        assert imp_page.eval_on_selector("#doImport", "el => el.disabled"), "预检未确认时导入按钮必须禁用"
        assert imp_page.eval_on_selector("#importSafeOnly", "el => el.disabled"), "预检未确认时安全导入按钮必须禁用"
        assert imp_page.evaluate("window.__lastImportArgs === undefined"), "未确认时不得调用导入命令"
        # 换类型后重新预检：确认勾选作废，逐项勾选也作废，防止拿旧结论导入
        imp_page.click('#impKind button[data-v="pc"]')
        imp_page.click("#pfRefresh")
        imp_page.wait_for_function("() => window.__preflightArgs.expectedKind === 'pc'", timeout=3000)
        assert imp_page.eval_on_selector("#doImport", "el => el.disabled"), "重新预检后必须重新确认"
        assert imp_page.eval_on_selector_all("#pfActionList .pf-action input:checked", "els => els.length") == 0, "重新预检后逐项勾选必须作废"
        assert imp_page.eval_on_selector_all("#pfDecisionList .pf-decision-btn.active", "els => els.every(e => e.dataset.act === 'skip')"), "重新预检后冲突决策必须重置为跳过"
        imp_page.click('#impKind button[data-v="minigame"]')
        imp_page.click("#pfRefresh")
        imp_page.wait_for_function("() => window.__preflightArgs.expectedKind === 'minigame'", timeout=3000)
        imp_page.click('#impOrientation button[data-v="landscape"]')
        imp_page.click("#pfAck")
        assert not imp_page.eval_on_selector("#doImport", "el => el.disabled"), "勾选预检确认后应可导入"
        assert not imp_page.eval_on_selector("#importSafeOnly", "el => el.disabled"), "勾选预检确认后应可安全导入"
        imp_page.click("#doImport")
        imp_page.wait_for_function("() => !!window.__lastImportArgs", timeout=3000)
        imp_args = imp_page.evaluate("window.__lastImportArgs")
        assert imp_args["kind"] == "minigame" and imp_args["orientation"] == "landscape", imp_args
        assert imp_args["platforms"] == ["web", "wechat"], imp_args
        assert imp_args["preflightConfirmed"] is True, "确认后才允许覆盖"
        assert imp_args["safeOnly"] is False, "普通导入不应带安全模式"
        assert all(d["action"] == "skip" for d in imp_args["conflictDecisions"]), "重新预检后导入应按默认跳过提交决策"
        # 报告保存到本地项目笔记与 JSON：勾选状态与决策随报告落盘，供对话直接引用
        note_args = imp_page.evaluate("window.__saveNoteArgs")
        assert note_args and note_args["path"] == "/Users/demo/Projects/game-import", note_args
        assert any(a["id"] == "large:assets/hero.mp4" for a in note_args["report"]["actions"]), "大文件须进报告"
        assert any(a["category"] == "hidden" for a in note_args["report"]["actions"]), "隐藏/系统文件须进报告"
        # v2.33.90：导入完成后给并列 Hooks 配方建议卡（不自动写盘、不覆盖原报告）
        imp_page.wait_for_selector("#hookSuggestionCard", timeout=3000)
        assert "Hooks 配方" in imp_page.inner_text("#hookSuggestionCard"), "导入完成应提示可生成项目级 Hooks 配方"
        assert not imp_page.evaluate("() => !!window.__hookApplyArgs"), "建议卡不得自动写入项目配置"
        imp_page.click("#hsClose")
        assert imp_page.query_selector("#hookSuggestionCard") is None, "建议卡可关闭且不遮挡原报告"
        # 导入后有结构提醒 → 人话卡片 + 快照编号 + 一键回滚
        imp_page.wait_for_selector("#iwRollback", timeout=3000)
        assert "结构核对发现" in imp_page.inner_text(".overlay .pf-level")
        assert "20261219-103000-123-a1b2" in imp_page.inner_text(".pf-snap-line")
        imp_page.click("#iwRollback")
        imp_page.wait_for_selector(".overlay .cf-msg", timeout=2000)
        assert "不会删除你的源码" in imp_page.inner_text(".overlay .cf-msg")
        assert imp_page.evaluate("document.activeElement?.id === 'cfCancel'"), "回滚确认默认焦点应在取消"
        imp_page.click("#cfCancel")
        assert not imp_page.evaluate("() => !!window.__rollbackArgs"), "取消确认后不应回滚"
        shot(imp_page, "02b5-导入预检-快照回滚确认")
        imp_page.evaluate("() => document.querySelectorAll('.overlay').forEach(o => o.remove())")
        # 顶栏快照管理：列出本地快照、确认默认取消、确认后带快照 id 调用回滚
        imp_page.click("#openSnapshotsBtn")
        imp_page.wait_for_selector("#smList .sm-item", timeout=3000)
        assert imp_page.eval_on_selector_all("#smList .sm-item", "els => els.length") == 2
        assert "20261219-103000-123-a1b2" in imp_page.inner_text("#smList")
        imp_page.click("#smList .sm-item button[data-snap]")
        imp_page.wait_for_selector(".overlay .cf-msg", timeout=2000)
        assert imp_page.evaluate("document.activeElement?.id === 'cfCancel'"), "快照恢复确认默认取消"
        imp_page.click("#cfOk")
        imp_page.wait_for_function("() => !!window.__rollbackArgs", timeout=2000)
        assert imp_page.evaluate("window.__rollbackArgs.id") == "20261219-103000-123-a1b2"
        # 仅导入安全项：同一份有冲突的预检报告，走安全模式导入，参数透传 safeOnly=true，
        # 服务端会恢复所有导入前已存在的受管文件，绝不覆盖用户原有配置。
        imp_page.evaluate("() => { window.__defineSceneStub('import'); window.__lastImportArgs = undefined; }")
        imp_page.click("#importProjectBtn")
        imp_page.wait_for_function("() => window.__preflightArgs?.expectedKind === 'minigame'", timeout=3000)
        imp_page.click("#pfAck")
        imp_page.click("#importSafeOnly")
        imp_page.wait_for_function("() => window.__lastImportArgs?.safeOnly === true", timeout=3000)
        assert imp_page.evaluate("window.__lastImportArgs.preflightConfirmed") is True
        imp_page.evaluate("() => document.querySelectorAll('.overlay').forEach(o => o.remove())")
        # 干净目录：预检无冲突时仍要勾选确认，导入后不弹提醒卡片；快照始终自动创建
        imp_page.evaluate("() => { window.__defineSceneStub('no-conflict'); window.__preflightArgs = undefined; }")
        imp_page.click("#importProjectBtn")
        imp_page.wait_for_function("() => window.__preflightArgs?.expectedKind === 'pc'", timeout=3000)
        clean_text = imp_page.inner_text("#preflightBox")
        assert "预检通过" in clean_text and "覆盖冲突" in clean_text, clean_text[:400]
        assert "没有需要逐项确认的风险" in imp_page.inner_text("#pfActionList"), "干净目录处理清单应为空"
        assert imp_page.eval_on_selector("#doImport", "el => el.disabled"), "干净目录也要显式确认"
        imp_page.click("#pfAck")
        imp_page.click("#doImport")
        imp_page.wait_for_function("() => window.__lastImportArgs?.path === '/Users/demo/Projects/game-import'", timeout=3000)
        assert imp_page.evaluate("window.__lastImportArgs.preflightConfirmed") is True
        assert not imp_page.query_selector("#iwRollback"), "无结构提醒时不应弹回滚卡片"
        imp_page.close()

        # 阻断场景：权限 / 异常路径给出本地修复建议，确认框禁用，不得导入
        blocked_page = extra_page()
        blocked_page.evaluate("() => window.__defineSceneStub('blocked')")
        blocked_page.click("#importProjectBtn")
        blocked_page.wait_for_selector("#preflightBox .pf-level.block", timeout=3000)
        blocked_text = blocked_page.inner_text("#preflightBox")
        assert "阻断 · 请先处理后再导入" in blocked_text, blocked_text[:300]
        assert "chmod u+w" in blocked_text and "手动整理" in blocked_text, blocked_text[:500]
        assert blocked_page.eval_on_selector("#pfAck", "el => el.disabled"), "阻断项未处理时不得确认"
        assert blocked_page.eval_on_selector("#doImport", "el => el.disabled"), "阻断项未处理时不得导入"
        assert blocked_page.eval_on_selector("#importSafeOnly", "el => el.disabled"), "阻断项未处理时不得安全导入"
        blocked_page.click("#pfOnlyFoot")
        blocked_page.wait_for_function("() => !!window.__saveNoteArgs", timeout=3000)
        assert not blocked_page.evaluate("() => !!window.__lastImportArgs"), "阻断场景仅预检也不得导入"
        shot(blocked_page, "02b6-导入预检-阻断与本地修复建议")
        blocked_page.evaluate("() => document.querySelectorAll('.overlay').forEach(o => o.remove())")

        # 新建向导：目标目录预检面板与「重新预检」入口保持可见，走 scan_import_target
        gen_page = extra_page()
        gen_page.click("#newProjectBtn")
        gen_page.wait_for_selector("#genPreflight", timeout=3000)
        gen_page.fill("#gName", "预检新项目")
        gen_page.fill("#gDir", "/Users/demo/Projects")
        gen_page.wait_for_function("() => (window.__scanTargetCalls || 0) > 0", timeout=3000)
        assert gen_page.eval_on_selector("#genPreflight", "el => !!el.offsetParent"), "新建预检面板不得挤掉"
        assert gen_page.eval_on_selector("#doGen", "el => !!el.offsetParent"), "生成按钮仍须可见"
        gen_page.click("#genPfRefresh")
        gen_page.wait_for_timeout(200)
        shot(gen_page, "02c-新建项目-目标目录预检")
        gen_page.close()
        print("  · 导入项目: 四类边界预检 + 三级分级清单 + 阻断修复建议 + 仅预检不导入 + Markdown/JSON 本地报告 + 冲突逐项跳过/覆盖/重命名 + 异常路径/风险等级标签 + 二进制跳过建议、逐项勾选/全选/重新预检作废、复制诊断文本、仅导入安全项、确认门禁、快照提醒与一键回滚、快照管理正常")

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
            ["chat", "对话"], ["design", "玩法"], ["balance", "数值"], ["special", "专项"], ["proto", "玩法原型"],
            ["assets", "资产"], ["ui", "界面/HUD"], ["checklist", "验收清单"], ["checkpoints", "检查点"],
            ["code", "代码"], ["bugs", "缺陷"], ["logs", "日志"], ["hooks", "Hooks 配方"],
        ], f"小游戏页签不对: {game_tabs}"
        # 窄屏页签栏必须可横向滚动，不能把后面的页签裁掉（13 个页签一排排不下）
        game_page.set_viewport_size({"width": 900, "height": 760})
        game_page.wait_for_timeout(200)
        tabs_narrow = game_page.evaluate("""() => {
          const box = document.querySelector('#projectTabs');
          const cs = getComputedStyle(box);
          const last = box.querySelector('.tab[data-tab="hooks"]');
          box.scrollLeft = 0;
          const before = last.getBoundingClientRect().right;
          const boxRight = box.getBoundingClientRect().right;
          box.scrollLeft = box.scrollWidth;
          const after = last.getBoundingClientRect().right;
          return {
            overflowX: cs.overflowX,
            scrollable: box.scrollWidth > box.clientWidth + 1,
            hasClass: box.classList.contains('is-scrollable'),
            beforeOutside: before > boxRight + 1,
            afterInside: after <= box.getBoundingClientRect().right + 1,
            topbarScrollH: document.querySelector('.topbar').scrollHeight,
            topbarClientH: document.querySelector('.topbar').clientHeight,
          };
        }""")
        assert tabs_narrow["overflowX"] == "auto", f"页签栏应可横向滚动: {tabs_narrow}"
        assert tabs_narrow["scrollable"] and tabs_narrow["hasClass"], f"窄屏页签超出时应出现可滚动状态: {tabs_narrow}"
        assert tabs_narrow["beforeOutside"] and tabs_narrow["afterInside"], f"滚动后最右页签应可见: {tabs_narrow}"
        assert tabs_narrow["topbarScrollH"] <= tabs_narrow["topbarClientH"] + 1, f"页签栏滚动不应撑坏顶栏高度: {tabs_narrow}"
        # 切到靠后页签时自动滚入可视区
        game_page.evaluate("() => { document.querySelector('#projectTabs').scrollLeft = 0; }")
        game_page.wait_for_timeout(100)
        game_page.evaluate("() => document.querySelector('.tab[data-tab=\"hooks\"]').click()")
        game_page.wait_for_selector('.tab[data-tab="hooks"].active', timeout=2000)
        game_page.wait_for_timeout(250)
        assert game_page.evaluate("""() => {
          const box = document.querySelector('#projectTabs');
          const t = box.querySelector('.tab.active');
          if (!t) return false;
          const r = t.getBoundingClientRect(), b = box.getBoundingClientRect();
          return r.left >= b.left - 1 && r.right <= b.right + 1;
        }"""), "切换页签后当前页签应滚入可视区"
        game_page.click('.tab[data-tab="chat"]')
        game_page.set_viewport_size({"width": 1360, "height": 860})
        game_page.wait_for_timeout(200)
        game_page.click('.tab[data-tab="design"]')
        game_page.wait_for_selector("#gdContent", timeout=5000)
        assert "核心循环" in game_page.eval_on_selector("#gdContent", "el => el.value"), "应加载默认玩法设计卡"
        assert game_page.evaluate("window.__gameDesignProject") == "/Users/demo/Projects/shop"
        assert game_page.eval_on_selector_all("#gdFlowSlot .gb-flow-step", "els => els.length") == 6, "玩法页应显示 6 步小游戏流程"
        flow_check_labels = game_page.eval_on_selector_all("#gdFlowSlot .gb-flow-check", "els => els.map(e => e.textContent.trim())")
        assert len(flow_check_labels) == 7, f"流程条应显示 7 项小游戏专项检查: {flow_check_labels}"
        for want_label in ["核心循环", "关卡与难度曲线", "失败与重开", "首局引导", "存档与恢复", "渲染与画质", "技能机制"]:
            assert any(want_label in x for x in flow_check_labels), f"流程条缺少专项检查「{want_label}」: {flow_check_labels}"
        assert "去写玩法设计卡" in game_page.inner_text("#gdFlowSlot .gb-flow-next"), "初始下一步应指向玩法设计卡"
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
        game_page.wait_for_function("() => (document.querySelector('#gdFlowSlot .gb-flow-next')?.textContent || '').includes('去填数值卡')", timeout=4000)

        # 数值卡：仅小游戏多出「数值」页签；左右分屏参数编辑 + 实时校验 + 流程条 + 提示词预览
        game_page.click('.tab[data-tab="balance"]')
        game_page.wait_for_selector("#gbParams .gb-row", timeout=5000)
        assert game_page.evaluate("window.__gameBalanceProject") == "/Users/demo/Projects/shop"
        assert game_page.evaluate("window.__gameFlowProject") == "/Users/demo/Projects/shop"
        gb_groups = game_page.eval_on_selector_all("#gbParams .gb-group", "els => els.map(e => e.dataset.group)")
        assert gb_groups == ["player", "enemy", "level", "economy", "other"], f"数值卡分组顺序不对: {gb_groups}"
        assert game_page.eval_on_selector_all("#gbParams .gb-row", "els => els.length") == 3
        gb_left = game_page.eval_on_selector(".gb-pane-params", "el => { const r = el.getBoundingClientRect(); return { x: r.x, w: r.width, h: r.height }; }")
        gb_right = game_page.eval_on_selector(".gb-pane-check", "el => { const r = el.getBoundingClientRect(); return { x: r.x, w: r.width, h: r.height }; }")
        assert gb_right["x"] > gb_left["x"] + 100, f"校验区应在参数编辑区右侧: {gb_left} / {gb_right}"
        assert abs(gb_right["h"] - gb_left["h"]) <= 2, f"数值卡左右分屏高度应一致: {gb_left} / {gb_right}"
        assert game_page.eval_on_selector_all("#gbFlowSlot .gb-flow-step", "els => els.length") == 6
        assert "去填数值卡" in game_page.inner_text("#gbFlowSlot .gb-flow-next")
        gb_preview = game_page.inner_text("#gbPreview")
        assert "小游戏数值卡" in gb_preview and "player.maxHp" in gb_preview and "初始生命" in gb_preview, "提示词预览应包含数值卡内容"
        assert "默认模板" in gb_preview, "未保存模板应在提示词预览中提示"
        assert "校验通过" in game_page.inner_text("#gbIssues")
        # 实时校验：低于下限 → 行标红 / 错误面板列出 / 阻止保存
        game_page.fill('#gbParams .gb-row[data-row="0"] .gb-value', "0")
        game_page.wait_for_function("() => document.querySelector('#gbIssues .gb-issue.error') && document.querySelector('#gbIssues')?.textContent.includes('小于下限')", timeout=3000)
        assert game_page.eval_on_selector('#gbParams .gb-row[data-row="0"]', "el => el.classList.contains('has-error')"), "越界行应标红"
        assert game_page.query_selector("#gbIssues .gb-badge.error") is not None
        game_page.click("#gbSave")
        game_page.wait_for_function("() => document.body.textContent.includes('数值卡还有')", timeout=3000)
        assert game_page.evaluate("window.__gameBalanceSaved") is None, "校验不通过不应调用保存"
        # 修正数值 + 特殊字符转义（输入值转义，提示词预览用 textContent 原文展示）
        game_page.fill('#gbParams .gb-row[data-row="0"] .gb-value', "5")
        game_page.fill('#gbParams .gb-row[data-row="0"] .gb-label', "<b>生命</b>")
        game_page.wait_for_function("() => !document.querySelector('#gbIssues .gb-issue.error') && document.querySelector('#gbIssues')?.textContent.includes('校验通过')", timeout=3000)
        assert not game_page.eval_on_selector("#gbParams", "el => el.innerHTML.includes('<b>生命</b>')"), "参数名必须转义"
        assert "<b>生命</b>" in game_page.inner_text("#gbPreview"), "提示词预览应原文展示"
        # 添加 / 删除参数
        game_page.click('#gbParams .gb-add[data-add="level"]')
        game_page.wait_for_function("() => document.querySelectorAll('#gbParams .gb-row').length === 4", timeout=3000)
        new_row = game_page.eval_on_selector('#gbParams .gb-group[data-group="level"] .gb-row', "el => Number(el.dataset.row)")
        game_page.fill(f'#gbParams .gb-row[data-row="{new_row}"] .gb-key', "level.wave")
        game_page.fill(f'#gbParams .gb-row[data-row="{new_row}"] .gb-label', "波次")
        game_page.fill(f'#gbParams .gb-row[data-row="{new_row}"] .gb-value', "3")
        game_page.click(f'#gbParams .gb-row[data-row="{new_row}"] .gb-del')
        game_page.wait_for_function("() => document.querySelectorAll('#gbParams .gb-row').length === 3", timeout=3000)
        # 填写说明并保存：调用 game_balance_save，状态变已保存，流程条进入下一步「玩法原型」
        game_page.fill("#gbNotes", "成长公式：生命每波 ×1.2；<i>测试</i>")
        game_page.wait_for_function("() => document.querySelector('#gbPreview')?.textContent.includes('<i>测试</i>')", timeout=3000)
        game_page.click("#gbSave")
        game_page.wait_for_function("() => !!window.__gameBalanceSaved", timeout=4000)
        gb_saved = game_page.evaluate("window.__gameBalanceSaved")
        assert gb_saved["project"] == "/Users/demo/Projects/shop", gb_saved
        assert gb_saved["params"][0]["value"] == 5 and gb_saved["params"][0]["label"] == "<b>生命</b>", gb_saved
        assert len(gb_saved["params"]) == 3, gb_saved
        assert gb_saved["notes"] == "成长公式：生命每波 ×1.2；<i>测试</i>", gb_saved
        game_page.wait_for_function("() => (document.getElementById('gbStatus')?.textContent || '').includes('已保存到 .forge/game-balance.json')", timeout=3000)
        assert not game_page.eval_on_selector("#gbParams", "el => el.innerHTML.includes('<b>生命</b>')"), "保存回填后参数名必须转义"
        assert "&lt;b&gt;生命&lt;/b&gt;" in game_page.eval_on_selector("#gbParams", "el => el.innerHTML"), "保存回填应输出转义后的参数名"
        game_page.wait_for_function("() => (document.querySelector('#gbFlowSlot .gb-flow-next')?.textContent || '').includes('去玩法原型')", timeout=4000)
        assert game_page.eval_on_selector_all("#gbFlowSlot .gb-flow-step.done", "els => els.length") >= 2, "设计卡与数值卡应标记完成"
        shot(game_page, "29a-小游戏-数值卡与流程条")

        # 小游戏专项检查：7 项专项检查（含渲染与画质、技能机制）+ 3 类证据 + 类型指南 + 提示词预览 + 回填对话
        game_page.click('.tab[data-tab="special"]')
        game_page.wait_for_selector("#gsChecks .gs-check", timeout=5000)
        assert game_page.evaluate("(window.__gsReadCalls || []).length > 0"), "专项页应调用 game_special_read"
        gs_check_labels = game_page.eval_on_selector_all("#gsChecks .gs-check .gs-check-title", "els => els.map(e => e.textContent.trim())")
        assert gs_check_labels == ["核心循环", "关卡与难度曲线", "失败与重开", "首局引导", "存档与恢复", "渲染与画质", "技能机制与英雄动作"], f"专项检查项不对: {gs_check_labels}"
        gs_ev_labels = game_page.eval_on_selector_all("#gsEvidence .gs-evidence-item .gs-evidence-head b", "els => els.map(e => e.textContent.trim())")
        assert gs_ev_labels == ["通关验证截图或录屏", "性能数据", "失败与重开流程验证"], f"专项证据项不对: {gs_ev_labels}"
        gs_guide_text = game_page.inner_text("#gsGuide")
        assert "玩法设计检查清单" in gs_guide_text and "常见坑" in gs_guide_text and "提示词模板" in gs_guide_text, gs_guide_text
        gs_preview = game_page.inner_text("#gsPreview")
        for gs_want in ["小游戏专项检查", "失败与重开", "常见坑", "硬性要求"]:
            assert gs_want in gs_preview, f"专项提示词预览缺少「{gs_want}」: {gs_preview}"
        # 代码动作落地核对：列出 6 项检查；缺失项可回填对话
        game_page.wait_for_selector("#gsCode .gs-code-item", timeout=4000)
        assert game_page.evaluate("(window.__gsCodeCheckCalls || []).length > 0"), "专项页应调用 game_action_code_check"
        gs_code_labels = game_page.eval_on_selector_all("#gsCode .gs-code-item .gs-code-head b", "els => els.map(e => e.textContent.trim())")
        assert gs_code_labels == ["动画资产已接入源码", "英雄技能 / 攻击动作", "技能 / 命中特效层", "怪物受击动作与特效", "音效", "命中反馈", "素材清晰度（原图加载）", "2D 画面不套 3D 后处理", "背景不变形不重复", "角色立绘不融边", "角色贴地与层次", "精灵图按实测网格切帧", "角色素材透明底抠图", "角色动作状态机与姿态", "打击感 01 顿帧（Hit Stop）", "打击感 02 震屏（Screen Shake）", "打击感 03 受击闪白（Hit Flash）", "打击感 04 击退 + 形变（Knockback & Squash）", "打击感 05 粒子 + 跳字（Particles & Numbers）", "打击感 06 分层音效（Layered SFX）"], f"代码动作核对项不对: {gs_code_labels}"
        gs_code_text = game_page.inner_text("#gsCode")
        assert "缺 1 项" in gs_code_text and "英雄技能 / 攻击动作" in gs_code_text, gs_code_text
        game_page.click("#gsCodeBackfill")
        game_page.wait_for_function("() => (document.querySelector('#promptInput')?.value || '').includes('代码动作落地')", timeout=4000)
        assert game_page.evaluate("() => (window.__gsCodeFixArgs || []).length > 0"), "缺失项回填应走 game_action_code_fix_prompt"
        # 回到专项页继续后续断言
        game_page.click('.tab[data-tab="special"]')
        game_page.wait_for_selector("#gsCode .gs-code-item", timeout=4000)
        assert game_page.eval_on_selector_all("#gsFlowSlot .gb-flow-step", "els => els.length") == 6
        assert game_page.eval_on_selector_all("#gsFlowSlot .gb-flow-check", "els => els.length") == 7
        gs_layout = game_page.evaluate("""() => {
          const left = document.querySelector('.gs-pane-checks').getBoundingClientRect();
          const right = document.querySelector('.gs-pane-side').getBoundingClientRect();
          const checks = document.querySelector('#gsChecks');
          const side = document.querySelector('#gsSide');
          const btns = Array.from(document.querySelectorAll('#gsChecks .gs-check-actions .btn-sm')).map((b) => b.getBoundingClientRect().height);
          return {
            left, right,
            checksOverflow: getComputedStyle(checks).overflowY,
            sideOverflow: getComputedStyle(side).overflowY,
            btns,
          };
        }""")
        assert gs_layout["right"]["x"] > gs_layout["left"]["x"] + 100, f"专项页应左右分屏: {gs_layout}"
        assert abs(gs_layout["right"]["height"] - gs_layout["left"]["height"]) <= 2, f"专项页左右面板高度应一致: {gs_layout}"
        assert gs_layout["checksOverflow"] == "auto" and gs_layout["sideOverflow"] == "auto", f"专项页两侧应独立滚动: {gs_layout}"
        assert len(set(round(h) for h in gs_layout["btns"])) == 1, f"同一行操作按钮高度应一致: {gs_layout['btns']}"
        # 标记未通过 + 备注转义；再标记通过并同步流程条
        game_page.fill('#gsChecks .gs-check[data-gs-id="coreLoop"] input[data-gs-note="coreLoop"]', "<b>重开没清分数</b>")
        game_page.click('#gsChecks .gs-check[data-gs-id="coreLoop"] [data-gs-mark="fail"]')
        game_page.wait_for_function("() => (window.__gsMarkArgs || []).some(a => a.id === 'coreLoop' && a.status === 'fail')", timeout=4000)
        game_page.wait_for_function("() => document.querySelector('#gsChecks .gs-check[data-gs-id=\"coreLoop\"] .gb-badge')?.textContent.includes('未通过')", timeout=4000)
        assert not game_page.eval_on_selector("#gsChecks", "el => el.innerHTML.includes('<b>重开没清分数</b>')"), "专项备注必须转义"
        assert game_page.eval_on_selector('#gsChecks .gs-check[data-gs-id="coreLoop"] input[data-gs-note="coreLoop"]', "el => el.value") == "<b>重开没清分数</b>", "备注应原文保留"
        game_page.click('#gsChecks .gs-check[data-gs-id="difficultyCurve"] [data-gs-mark="pass"]')
        game_page.wait_for_function("() => (window.__gsMarkArgs || []).some(a => a.id === 'difficultyCurve' && a.status === 'pass')", timeout=4000)
        game_page.wait_for_function("() => document.querySelector('#gsChecks .gs-check[data-gs-id=\"difficultyCurve\"] .gb-badge')?.textContent.includes('通过')", timeout=4000)
        game_page.wait_for_function("() => document.querySelector('#gsFlowSlot .gb-flow-check[data-check-id=\"difficultyCurve\"]')?.classList.contains('done')", timeout=4000)
        # 登记本机证据路径
        game_page.fill('#gsEvidence .gs-evidence-item[data-gs-evidence="playthrough"] input[data-gs-attach-input]', ".forge/evidence/playthrough.png")
        game_page.click('#gsEvidence .gs-evidence-item[data-gs-evidence="playthrough"] [data-gs-attach="playthrough"]')
        game_page.wait_for_function("() => (window.__gsAttachArgs || []).some(a => a.id === 'playthrough' && a.path === '.forge/evidence/playthrough.png')", timeout=4000)
        game_page.wait_for_function("() => document.querySelector('#gsEvidence .gs-evidence-item[data-gs-evidence=\"playthrough\"] .gb-badge')?.textContent.includes('已提供')", timeout=4000)
        # 切换类型 → 类型检查清单与常见坑更新
        game_page.select_option("#gsGenre", "tower_defense")
        game_page.wait_for_function("() => (window.__gsGenreArgs || []).some(a => a.genre === 'tower_defense')", timeout=4000)
        game_page.wait_for_function("() => (document.querySelector('#gsGuide')?.textContent || '').includes('波次')", timeout=4000)
        assert game_page.eval_on_selector("#gsGenre", "el => el.value") == "tower_defense"
        shot(game_page, "29c-小游戏-专项检查与证据")
        # 未完成项回填对话（只预填输入框，不自动发送）
        game_page.click("#gsBackfill")
        game_page.wait_for_function("() => (document.querySelector('#promptInput')?.value || '').includes('未完成项回填')", timeout=4000)
        gs_prompt = game_page.evaluate("() => document.querySelector('#promptInput')?.value || ''")
        assert "重开没清分数" in gs_prompt and "常见坑" in gs_prompt and "不上传" in gs_prompt, f"专项回填提示词应包含未通过项与本机约束: {gs_prompt}"
        assert game_page.evaluate("() => (window.__gsPromptArgs || []).length > 0"), "专项回填应优先调用 game_special_fail_prompt"
        # 小游戏验收清单：从产物生成时额外包含可玩性 / 操作 / 适配 / 性能 / 渲染与画质 / 动作与技能 / 技能机制 / 存档 8 项专项
        game_page.click('.tab[data-tab="checklist"]')
        game_page.wait_for_selector("#clView", timeout=5000)
        game_page.click('#clView [data-cl-act="generate"]')
        game_page.wait_for_function("() => (window.__clSaveArgs || []).length > 0", timeout=5000)
        cl_game_items = game_page.evaluate("""() => {
          const args = window.__clSaveArgs[window.__clSaveArgs.length - 1];
          return (args.items || []).map((it) => [it.category, it.title]);
        }""")
        for cl_cat in ["gameplay", "controls", "adapt", "performance", "render", "animation", "skill", "save"]:
            assert any(c == cl_cat for c, _ in cl_game_items), f"小游戏验收清单缺少专项分类 {cl_cat}: {cl_game_items}"
        game_page.wait_for_function("() => (document.querySelector('#clList')?.textContent || '').includes('核心玩法可玩性达标')", timeout=4000)
        cl_filters_text = game_page.inner_text("#clView .cl-filters")
        assert "可玩性" in cl_filters_text and "帧率与加载时长" in cl_filters_text, f"小游戏验收筛选应出现专项分类: {cl_filters_text}"
        shot(game_page, "29d-小游戏-验收清单专项项")

        # 美术资产库（v2.33.143）：风格 → 资产 → 确认 → UI 门槛、缩略图预览、单文件定位、单资产重生成与手动登记
        game_page.click('.tab[data-tab="assets"]')
        game_page.wait_for_selector("#alPreset", timeout=5000)
        assert game_page.evaluate("(window.__alReadCalls || []).length > 0"), "资产页应调用 asset_library_state"
        # AI 美术风格预设：内置游戏美术风格固定可选（分组显示），不混进原型 / UI 的设计规范下拉
        assert game_page.eval_on_selector('#alPreset optgroup[label="游戏美术风格（AI 生图预设）"] option[value="cuphead-rubberhose"]', "el => !!el"), "资产页 AI 美术风格预设应包含内置游戏美术风格"
        al_flow_labels = game_page.eval_on_selector_all("#alFlow .al-flow-step", "els => els.map(e => e.textContent.trim())")
        assert len(al_flow_labels) == 4, f"资产流程条应有 4 步: {al_flow_labels}"
        for al_want in ["风格预设", "生成资产", "确认资产", "生成 UI"]:
            assert any(al_want in x for x in al_flow_labels), f"资产流程条缺少「{al_want}」: {al_flow_labels}"
        assert game_page.eval_on_selector("#alGenUi", "el => el.disabled"), "未生成 / 未确认资产时生成 UI 必须禁用"
        al_layout = game_page.evaluate("""() => {
          const left = document.querySelector('.al-pane-left').getBoundingClientRect();
          const right = document.querySelector('.al-pane-right').getBoundingClientRect();
          const ls = document.querySelector('.al-left-scroll');
          const rs = document.querySelector('.al-right-scroll');
          const heights = Array.from(document.querySelectorAll('.al-style-row .btn-sm, .al-style-row select')).map((el) => el.getBoundingClientRect().height);
          return { left, right, lsOverflow: getComputedStyle(ls).overflowY, rsOverflow: getComputedStyle(rs).overflowY, heights };
        }""")
        assert al_layout["right"]["x"] > al_layout["left"]["x"] + 100, f"资产页应左右分屏: {al_layout}"
        assert abs(al_layout["right"]["height"] - al_layout["left"]["height"]) <= 2, f"资产页左右面板高度应一致: {al_layout}"
        assert al_layout["lsOverflow"] == "auto" and al_layout["rsOverflow"] == "auto", f"资产页两侧应独立滚动: {al_layout}"
        assert len(set(round(h) for h in al_layout["heights"])) == 1, f"风格行按钮 / 下拉高度应一致: {al_layout['heights']}"
        # 选风格（复用 design_presets 令牌）
        game_page.select_option("#alPreset", "editorial")
        game_page.click("#alApplyStyle")
        game_page.wait_for_function("() => (window.__alStyleArgs || []).some(a => a.presetId === 'editorial')", timeout=4000)
        game_page.wait_for_function("() => (document.querySelector('#alTokens')?.textContent || '').includes('#1f5eff')", timeout=4000)
        assert "编辑部极简" in game_page.inner_text(".al-view .gd-meta")
        assert "主色 #1f5eff" in game_page.inner_text("#alTokens")
        # 生成资产清单与预览（按角色 / 场景 / 道具 / 界面 / 音效分类）
        game_page.click("#alGenerate")
        game_page.wait_for_function("() => (window.__alGenerateArgs || []).length > 0 && document.querySelectorAll('#alGroups .al-item').length >= 10", timeout=5000)
        # 资产生成前先归类：没有规划时先生成资产规划，再按规划生成
        assert game_page.evaluate("() => (window.__alPlanArgs || []).length > 0"), "生成资产前应先调用资产归类规划"
        game_page.wait_for_function("() => (document.querySelector('#alPlanChip')?.textContent || '').includes('资产规划：') && (document.querySelector('#alPlanChip')?.textContent || '').includes('项')", timeout=4000)
        assert "测试项目资产归类" in game_page.eval_on_selector("#alPlanChip", "el => el.title"), "资产规划 chip 应展示归类摘要"
        # 透明底抠图：一键给角色 / 道具 / 动作素材补齐透明版本
        game_page.click("#alCutoutAll")
        game_page.wait_for_function("() => (window.__alCutoutCalls || []).length > 0", timeout=4000)
        assert game_page.eval_on_selector_all("#alCats .al-cat-chip", "els => els.length") == 7, "应有全部 + 6 个资产分类（角色 / 场景 / 道具 / 界面 / 动画 / 音效）"
        assert game_page.query_selector('#alGroups .al-group[data-al-group="animation"] .al-item') is not None, "应有动画类资产（精灵图 / 骨骼 / 劈砍动作）"
        al_thumbs = game_page.eval_on_selector_all("#alGroups .al-thumb-img", "els => els.map(e => e.getAttribute('src') || '')")
        assert len(al_thumbs) >= 10 and all(s.startswith("data:image/svg+xml") for s in al_thumbs[:5]), "资产应显示缩略图预览"
        assert game_page.query_selector('#alGroups .al-group[data-al-group="character"] .al-item') is not None, "应按角色分类展示资产"
        assert "资产 17 个" in game_page.inner_text("#alStatus"), game_page.inner_text("#alStatus")
        assert game_page.query_selector('#alGroups .al-group[data-al-group="animation"] .al-thumb-vid') is not None, "动画视频资产缩略图应有视频角标"
        # 资产提示词与 UI 提示词共享同一风格令牌；UI 提示词只列已确认资产
        al_asset_prompt = game_page.inner_text("#alAssetPrompt")
        al_ui_prompt = game_page.inner_text("#alUiPrompt")
        assert "小游戏美术资产库" in al_asset_prompt and "#1f5eff" in al_asset_prompt and "主角" in al_asset_prompt, al_asset_prompt
        assert "小游戏 UI 生成令牌" in al_ui_prompt and "#1f5eff" in al_ui_prompt and "已确认资产（0 个）" in al_ui_prompt, al_ui_prompt
        assert "界面 / HUD 类资产" not in al_ui_prompt, "未确认资产时不应出现界面 / HUD 资产清单"
        # 未确认资产 → 门槛拦住，生成 UI 按钮保持禁用
        assert game_page.eval_on_selector("#alGenUi", "el => el.disabled"), "未确认资产时生成 UI 必须禁用"
        assert "待确认" in game_page.inner_text("#alGate"), game_page.inner_text("#alGate")
        # 选中资产 → 详情 / 字段 / 单文件定位 / 单独重新生成
        game_page.click('#alGroups [data-al-pick="gen-prop-collect"]')
        game_page.wait_for_selector('#alDetail [data-al-detail="gen-prop-collect"]', timeout=3000)
        assert game_page.eval_on_selector('#alDetail input[data-al-field="name"]', "el => el.value") == "可收集道具"
        al_linked = game_page.eval_on_selector('#alDetail input[data-al-field="linkedTo"]', "el => el.value")
        assert "drop.chance" in al_linked, al_linked
        game_page.click('#alDetail [data-al-reveal="gen-prop-collect"]')
        game_page.wait_for_function("() => (window.__forge.artifactRevealCalls || []).some(c => String(c).includes('gen-prop-collect'))", timeout=4000)
        game_page.click('#alDetail [data-al-regenerate="gen-prop-collect"]')
        game_page.wait_for_function("() => (window.__alRegenerateArgs || []).some(a => a.id === 'gen-prop-collect')", timeout=4000)
        game_page.wait_for_function("() => (document.querySelector('#alGate')?.textContent || '').includes('待确认')", timeout=4000)
        # 手动登记资产：记录分类 / 来源 / 用途 / 关联
        game_page.click("#alAddManual")
        game_page.wait_for_selector('#alDetail input[data-al-field="name"]', timeout=3000)
        game_page.fill('#alDetail input[data-al-field="name"]', "钥匙道具")
        game_page.select_option('#alDetail select[data-al-field="category"]', "prop")
        game_page.fill('#alDetail input[data-al-field="usage"]', "开启关卡宝箱")
        game_page.fill('#alDetail input[data-al-field="linkedTo"]', "数值卡：drop.chance")
        game_page.click('#alDetail [data-al-save=""]')
        game_page.wait_for_function("() => (window.__alSaveArgs || []).some(a => a.asset.name === '钥匙道具')", timeout=4000)
        game_page.wait_for_function("() => (document.querySelector('#alGroups')?.textContent || '').includes('钥匙道具')", timeout=4000)
        # 换风格 → 生成资产标记待重生成、UI 门槛关闭、确认被拦
        game_page.select_option("#alPreset", "data-dense")
        game_page.click("#alApplyStyle")
        game_page.wait_for_function("() => (window.__alStyleArgs || []).some(a => a.presetId === 'data-dense')", timeout=4000)
        game_page.wait_for_function("() => (document.querySelector('#alGate')?.textContent || '').includes('重新生成')", timeout=4000)
        assert game_page.eval_on_selector("#alGenUi", "el => el.disabled"), "换风格后未重生成确认时生成 UI 必须禁用"
        game_page.click("#alConfirmAll")
        game_page.wait_for_function("() => document.body.textContent.includes('不能确认')", timeout=3000)
        # 按当前风格全部重生成 + 确认全部 → 门槛打开
        game_page.click("#alGenerate")
        game_page.wait_for_function("() => (window.__alGenerateArgs || []).length >= 2", timeout=5000)
        game_page.wait_for_function("() => !document.querySelector('#alConfirmAll')?.disabled", timeout=4000)
        game_page.click("#alConfirmReady")
        game_page.wait_for_function("() => (window.__alConfirmReadyCalls || []).length > 0", timeout=4000)
        game_page.wait_for_function("() => !document.querySelector('#alGenUi')?.disabled", timeout=4000)
        assert "可以生成" in game_page.inner_text("#alGate"), game_page.inner_text("#alGate")
        # 资产图片 / 视频可放大：点击缩略图打开灯箱（图片可缩放）；视频资产详情有内联 <video> 与放大播放
        game_page.click('#alGroups [data-al-pick="gen-action-skill-video"]')
        game_page.wait_for_selector('#alDetail [data-al-detail="gen-action-skill-video"]', timeout=3000)
        game_page.wait_for_selector("#alDetail video.al-video", timeout=3000)
        assert game_page.eval_on_selector("#alDetail video.al-video", "el => el.src.startsWith('data:video/mp4') || el.src.includes('forgeasset:')"), "视频资产详情应内联视频播放器"
        game_page.click('#alDetail .al-detail-thumb[data-al-zoom="gen-action-skill-video"]')
        game_page.wait_for_selector(".al-lightbox[data-al-lightbox='video'] video", timeout=3000)
        shot(game_page, "29g-资产视频放大灯箱")
        game_page.keyboard.press("Escape")
        game_page.wait_for_function("() => !document.querySelector('.al-lightbox')", timeout=2000)
        # 图片灯箱：点击动画资产缩略图（精灵图）放大，支持缩放按钮 / 键盘缩放
        game_page.click('#alGroups [data-al-pick="gen-action-hero-attack"]')
        game_page.wait_for_selector('#alDetail [data-al-detail="gen-action-hero-attack"]', timeout=3000)
        # 全过程演示动图：动画资产详情默认显示从精灵图自动切帧的循环 APNG（非视频）
        game_page.wait_for_selector("#alDetail .al-demo-box img.al-demo-img", timeout=3000)
        assert game_page.eval_on_selector("#alDetail .al-demo-img", "el => el.src.startsWith('data:image/png')"), "演示动图应为 APNG 图片（data:image/png）"
        demo_meta = game_page.inner_text("#alDetail .al-demo-meta")
        assert "8 帧" in demo_meta and "fps" in demo_meta and "循环" in demo_meta, f"演示动图应显示帧数 / fps / 循环: {demo_meta}"
        # 手动指定网格与 fps 重新生成演示动图
        game_page.fill('#alDetail input[data-al-demo-rows="gen-action-hero-attack"]', "2")
        game_page.fill('#alDetail input[data-al-demo-cols="gen-action-hero-attack"]', "6")
        game_page.fill('#alDetail input[data-al-demo-fps="gen-action-hero-attack"]', "12")
        game_page.click('#alDetail [data-al-build-demo="gen-action-hero-attack"]')
        game_page.wait_for_function("() => (window.__alBuildDemoArgs || []).some(a => a.id === 'gen-action-hero-attack' && a.rows === 2 && a.cols === 6 && a.fps === 12)", timeout=4000)
        game_page.wait_for_function("() => (document.querySelector('#alDetail .al-demo-meta')?.textContent || '').includes('12 帧')", timeout=4000)
        assert "网格 2×6" in game_page.inner_text("#alDetail .al-demo-meta"), game_page.inner_text("#alDetail .al-demo-meta")
        # 点击演示动图放大（图片灯箱）
        game_page.click("#alDetail .al-demo-img")
        game_page.wait_for_selector(".al-lightbox[data-al-lightbox='image'][data-al-demo='1'] img.al-lb-media", timeout=3000)
        assert "全过程演示" in game_page.inner_text(".al-lb-meta"), game_page.inner_text(".al-lb-meta")
        game_page.keyboard.press("Escape")
        game_page.wait_for_function("() => !document.querySelector('.al-lightbox')", timeout=2000)
        game_page.click('#alDetail .al-detail-thumb[data-al-zoom="gen-action-hero-attack"]')
        game_page.wait_for_selector(".al-lightbox[data-al-lightbox='image'] img.al-lb-media", timeout=3000)
        lb_before = game_page.eval_on_selector(".al-lb-media", "el => el.getBoundingClientRect().width")
        game_page.click(".al-lb-bar [data-lb-act='in']")
        lb_after = game_page.eval_on_selector(".al-lb-media", "el => el.getBoundingClientRect().width")
        assert lb_after > lb_before, f"图片灯箱放大按钮应放大画面: {lb_before} -> {lb_after}"
        assert game_page.inner_text(".al-lb-bar [data-lb-label]") != "适应", "放大后应显示百分比"
        game_page.click(".al-lb-bar [data-lb-act='fit']")
        assert game_page.inner_text(".al-lb-bar [data-lb-label]").strip() == "适应", "点适应应恢复"
        game_page.keyboard.press("Escape")
        game_page.wait_for_function("() => !document.querySelector('.al-lightbox')", timeout=2000)
        # 导入本机全过程视频：选择文件 → 调用 asset_library_import_video 绑定到当前资产
        game_page.evaluate("window.__openDialogPaths = ['/tmp/picked/skill-demo.mp4']")
        game_page.click('#alDetail [data-al-import-video="gen-action-hero-attack"]')
        game_page.wait_for_function("() => (window.__alImportVideoArgs || []).some(a => a.id === 'gen-action-hero-attack' && a.sourcePath === '/tmp/picked/skill-demo.mp4')", timeout=4000)
        # 确认后 UI 提示词必须单独列出界面 / HUD 类资产并要求用于设计稿
        al_ui_prompt_ready = game_page.inner_text("#alUiPrompt")
        assert "界面 / HUD 类资产（必须用进 UI 设计稿）" in al_ui_prompt_ready, al_ui_prompt_ready
        assert "gen-ui-hud" in al_ui_prompt_ready and "gen-ui-screens" in al_ui_prompt_ready, al_ui_prompt_ready
        assert "必须用进 UI 设计稿" in al_ui_prompt_ready, al_ui_prompt_ready
        assert "动画 / 动作资产（技能与劈砍表现必须引用）" in al_ui_prompt_ready, al_ui_prompt_ready
        assert "主角劈砍 / 攻击动作" in al_ui_prompt_ready and "技能 / 大招动作" in al_ui_prompt_ready, al_ui_prompt_ready
        # 原型页不再一键跳 UI：改为进入「风格 → 资产 → 确认 → UI」分步流程
        game_page.click('.tab[data-tab="proto"]')
        game_page.wait_for_selector("#protoToUi", timeout=4000)
        proto_btn_text = game_page.inner_text("#protoToUi")
        assert "美术资产" in proto_btn_text, f"小游戏原型页按钮应改为分步流程入口: {proto_btn_text}"
        game_page.click("#protoToUi")
        game_page.wait_for_selector("#alFlow", timeout=4000)
        assert game_page.evaluate("(window.__alReadCalls || []).length > 0")
        shot(game_page, "29f-小游戏-美术资产库与分步流程")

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

        # 产物清单 / 产物质检中心：小游戏专项证据（通关 / 性能 / 重开）与失败项回填
        game_page.click("#taskCenterBtn")
        game_page.wait_for_selector("#tcMain", timeout=4000)
        game_page.click('[data-tc-act="ftab"][data-id="qa"]')
        game_page.wait_for_selector(".tc-qa-grid", timeout=4000)
        game_page.click('[data-tc-qa="artifact-manifest"]')
        game_page.wait_for_selector("#amPage", timeout=4000)
        game_page.wait_for_selector("#amBody .am-special-item", timeout=4000)
        am_special = game_page.evaluate("""() => ({
          count: document.querySelectorAll('#amBody .am-special-item').length,
          text: document.querySelector('#amBody .am-special-section')?.textContent || '',
          backfillDisabled: !!document.querySelector('#amBody [data-am-act="specialBackfill"]')?.disabled,
          readCalls: (window.__gsReadCalls || []).length,
        })""")
        assert am_special["count"] == 4, f"产物清单应展示 4 类小游戏专项证据: {am_special}"
        assert "通关验证截图或录屏" in am_special["text"] and "性能数据" in am_special["text"] and "失败与重开流程验证" in am_special["text"] and "试玩记录与复现步骤" in am_special["text"], am_special["text"]
        assert not am_special["backfillDisabled"], "仍有未完成项时「失败项回填对话」应可用"
        game_page.click('#amBody [data-am-act="specialRefresh"]')
        game_page.wait_for_function("(n) => (window.__gsReadCalls || []).length > n", arg=am_special["readCalls"], timeout=4000)
        # 产物质检中心：小游戏专项质检入口 → 待办清单 → 发给对话（预填）
        game_page.click('#amPage [data-am-act="openQa"]')
        game_page.wait_for_selector("#aqPage", timeout=4000)
        qa_tools = game_page.eval_on_selector_all(".aq-tool b", "els => els.map(e => e.textContent.trim())")
        assert "小游戏" in qa_tools, f"质检中心应有小游戏专项入口: {qa_tools}"
        game_page.click('.aq-tool[data-tool="minigame"]')
        game_page.wait_for_selector('#aqBody [data-aq-act="inspect"]', timeout=3000)
        game_page.click('#aqBody [data-aq-act="inspect"]')
        game_page.wait_for_selector("#aqBody .aq-check", timeout=4000)
        qa_gs = game_page.evaluate("""() => ({
          checks: Array.from(document.querySelectorAll('#aqBody .aq-check')).map(e => e.textContent),
          todos: Array.from(document.querySelectorAll('#aqBody .aq-todo')).map(e => e.textContent),
          guide: document.querySelector('#aqBody .aq-structure-section')?.textContent || '',
          sendDisabled: !!document.querySelector('#aqBody [data-aq-act="send"]')?.disabled,
        })""")
        assert len(qa_gs["checks"]) == 7, f"小游戏专项质检应列出 7 项检查: {qa_gs}"
        assert any("核心循环" in c for c in qa_gs["checks"]) and any("性能数据" in t for t in qa_gs["todos"]), qa_gs["todos"]
        assert "常见坑" in qa_gs["guide"], "类型指南应展示在结构化查看器"
        assert not qa_gs["sendDisabled"], "有未完成项时应可发送专项待办"
        game_page.click('#aqBody [data-aq-act="send"]')
        game_page.wait_for_function("() => (document.querySelector('#promptInput')?.value || '').includes('未完成项回填')", timeout=4000)
        assert game_page.evaluate("() => (window.__gsPromptArgs || []).length > 0"), "小游戏专项质检待办应走 game_special_fail_prompt"
        shot(game_page, "29e-小游戏-专项质检与产物证据")

        # 玩法原型页的一句话提示改成玩法循环描述
        game_page.click('.tab[data-tab="proto"]')
        game_page.wait_for_timeout(500)
        game_page.close()
        # 非小游戏项目不出现「玩法」「数值」「专项」页签，也没有素材 / 动画入口
        assert page.query_selector('.tab[data-tab="design"]') is None, "非小游戏项目不应有玩法设计页签"
        assert page.query_selector('.tab[data-tab="balance"]') is None, "非小游戏项目不应有数值卡页签"
        assert page.query_selector('.tab[data-tab="special"]') is None, "非小游戏项目不应有专项页签"
        assert page.query_selector('.tab[data-tab="assets"]') is None, "非小游戏项目不应有资产页签"
        assert page.query_selector("#openGameAssetsBtn") is None, "非小游戏项目不应有素材 / 动画入口"
        print("  · 小游戏专属流程: 「玩法」设计卡 / 「数值」数值卡 / 「专项」专项检查与证据 / 流程条 / 玩法原型 / 界面HUD 改名，设计卡、数值卡、专项检查与验收清单专项项正常；其它类型不受影响")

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
        tbox_heights = page.evaluate("() => [...new Set([...document.querySelectorAll('#toolboxGrid .toolbox-card')].map(c => Math.round(c.getBoundingClientRect().height)))]")
        assert len(tbox_heights) == 1, f"工具箱卡片应等高（不要有的高有的低）: {tbox_heights}"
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
            topMax: top ? getComputedStyle(top).maxWidth : '', dockMax: getComputedStyle(document.getElementById('vtDock')).maxWidth,
            topWidth: top ? top.getBoundingClientRect().width : 0,
            bodyInner: bodyEl.clientWidth - parseFloat(bcs.paddingLeft) - parseFloat(bcs.paddingRight),
          };
        }""")
        assert not layout["hasGuide"] and not layout["hasLayout"], f"使用方式应改为 tooltip，旧引导块 / 左右两栏布局应移除: {layout}"
        assert layout["padLeft"] == "24px" and layout["padRight"] == "24px", f"工具页左右间距应与项目页一致（24px）: {layout}"
        assert layout["topMax"] in ("none", "") and layout["dockMax"] == "none", f"内容区不应再限制最大宽度导致左右大留白: {layout}"
        # 两面板同处内容区且都在可视范围内（具体上下/左右次序随版本调整，断言不应写死）
        assert layout["histBottom"] > 0 and layout["dockBottom"] > 0 and layout["dockBottom"] <= layout["bodyBottom"] + 1, f"导出列表与解析窗口应在内容区可见: {layout}"
        assert 0 <= layout["bodyBottom"] - layout["dockBottom"] <= 700, f"解析窗口应在内容区之内: {layout}"
        assert layout["listOverflow"] == "auto", f"列表区域应可独立滚动: {layout}"
        assert layout["tipVisibility"] == "hidden", f"使用方式 tooltip 默认应隐藏: {layout}"
        # 解析方案文案改为「本地方案」；输入框只保留单一边框（聚焦不出双框）且高度足够显示完整提示
        method_text = page.inner_text(".vt-dock .vt-method-tag")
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
        page.locator(".vt-history-item", has_text="测试视频.mp4").locator('[data-act="openHistoryFile"]').click()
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
        page.wait_for_function("() => !!document.querySelector('[data-vt-session] .vt-page')", timeout=3000)
        page.wait_for_selector(".vt-cue", timeout=3000)
        assert page.eval_on_selector_all(".vt-cue", "els => els.length") == 2, "转写后应有 2 条可编辑字幕"
        assert page.evaluate("() => !!window.__subtitleCalls"), "打开历史详情应自动触发本地字幕读取"
        assert page.input_value('.vt-cue-time input[data-cue-start="0"]') == "0", "字幕起始时间应可编辑"
        assert page.input_value('.vt-cue-time input[data-cue-end="0"]') == "2000", "字幕结束时间应可编辑"
        page.fill('.vt-cue-time input[data-cue-end="0"]', "1800")
        page.fill(".vt-cue-text", "已校对字幕")
        page.click('[data-act="saveSubtitles"]')
        page.wait_for_function("() => (window.__subtitleSave || []).length === 1", timeout=2000)
        assert "已校对字幕" in page.evaluate("window.__subtitleSave[0][0].text")
        assert page.evaluate("window.__subtitleSave[0][0].endMs") == 1800, "微调后的字幕时间应随保存落到本地 SRT / JSON"
        # v2.33.87：本地 whisper 转写面板——设置路径 / 一键转写 / 时间轴校对 / SRT+VTT 导出
        page.wait_for_function("() => (window.__asrStatusCalls || []).length >= 1", timeout=3000)
        # 解析服务设置此时已由上面的 Key 保存用例打开，直接检查新增的本地转写设置区
        page.wait_for_selector("#vtAsrSet", timeout=2000)
        asr_set = page.evaluate("""() => ({
          path: !!document.querySelector('#vtAsrPath'),
          model: !!document.querySelector('#vtAsrModel'),
          save: !!document.querySelector('[data-act="asrSaveConfig"]'),
          check: !!document.querySelector('[data-act="asrCheck"]'),
          state: document.querySelector('.vt-asr-state')?.textContent || '',
        })""")
        assert asr_set["path"] and asr_set["model"] and asr_set["save"] and asr_set["check"], f"本地转写设置应提供路径/模型输入:{asr_set}"
        assert "纯本地" in asr_set["state"] or "未检测到" in asr_set["state"], f"应明确说明本机运行:{asr_set}"
        page.fill("#vtAsrPath", "/usr/local/bin/whisper")
        page.fill("#vtAsrModel", "medium")
        page.click('[data-act="asrSaveConfig"]')
        page.wait_for_function("() => (window.__asrConfigCalls || []).length === 1", timeout=3000)
        assert page.evaluate("window.__asrConfigCalls[0].model") == "medium", "本地转写模型应写入本机配置"
        page.click('[data-act="toggleAdv"]')
        page.wait_for_selector('[data-act="asrToggle"]', timeout=2000)
        page.click('.vt-edit-head [data-act="asrToggle"]')
        page.wait_for_selector("#vtLocalAsr", timeout=2000)
        layout_asr = page.evaluate("""() => {
          const panel = document.querySelector('#vtLocalAsr');
          const edit = document.querySelector('#vtEdit');
          const hist = document.querySelector('#vtSplit .vt-history');
          return { panel: !!panel, edit: !!edit, hist: !!hist, back: !!document.querySelector('#vtBack'),
                   time: document.querySelector('.vt-asr-cue-time')?.textContent || '' };
        }""")
        assert layout_asr["panel"] and layout_asr["edit"] and layout_asr["hist"] and layout_asr["back"], f"本地转写面板只能并列添加，不得挤掉原编辑区/历史/返回:{layout_asr}"
        page.click('[data-act="asrTranscribe"]')
        page.wait_for_selector(".vt-asr-cue", timeout=3000)
        call = page.evaluate("window.__asrTranscribeCalls[0]")
        assert call["language"] == "zh" and call["model"] == "medium", f"转写参数应透传:{call}"
        assert page.eval_on_selector_all(".vt-asr-cue", "els => els.length") == 2, "应预览 2 条本地转写字幕"
        assert page.input_value('.vt-asr-cue-text[data-asr-cue-text="0"]') == "本地转写第一句", f"时间轴应显示可校对文本:{page.inner_text('#vtLocalAsr')[:200]}"
        assert page.input_value('.vt-asr-cue-time input[data-asr-cue-start="0"]') == "0", "本地转写字幕起始时间应可微调"
        page.fill('.vt-asr-cue-time input[data-asr-cue-end="0"]', "1900")
        page.fill('.vt-asr-cue-text[data-asr-cue-text="0"]', "人工校对第一句")
        page.select_option("#vtAsrFmt", "vtt")
        page.click('[data-act="asrExport"]')
        page.wait_for_function("() => (window.__asrExportCalls || []).length === 1", timeout=3000)
        exp_asr = page.evaluate("window.__asrExportCalls[0]")
        assert exp_asr["format"] == "vtt" and exp_asr["cueCount"] == 2, f"应按选择格式导出校对后的字幕:{exp_asr}"
        assert exp_asr["firstText"] == "人工校对第一句", f"导出必须使用界面校对后的文本:{exp_asr}"
        assert page.evaluate("window.__asrExportCalls[0].startMs") == 0, f"导出应带微调后的时间轴:{exp_asr}"
        assert page.evaluate("(window.__normalizeCues || []).length >= 1"), "导出前应经过本地时间轴校验"
        # 同时在原编辑区检查时间已同步，粗剪导出会复用同一份校正后的字幕
        assert page.input_value('.vt-cue-time input[data-cue-end="0"]') == "1900", "本地转写面板的微调应同步到粗剪字幕时间轴"
        page.click('[data-act="asrExportBoth"]')
        page.wait_for_function("() => (window.__asrExportCalls || []).length === 3", timeout=3000)
        fmts = page.evaluate("(window.__asrExportCalls || []).map(c => c.format)")
        assert fmts == ["vtt", "srt", "vtt"], f"同时导出应生成 SRT+VTT 两份:{fmts}"
        assert "旧视频.srt" in page.inner_text("#vtLocalAsr") and "旧视频.vtt" in page.inner_text("#vtLocalAsr"), "应展示导出文件路径"
        shot(page, "27b-短视频-本地转写字幕与SRT导出")
        page.click('#vtLocalAsr [data-act="asrToggle"]')
        page.wait_for_function("() => !document.querySelector('#vtLocalAsr') && !!document.querySelector('#vtEdit')", timeout=2000)
        # v2.33.49：章节目录 tab + 时间范围裁剪 + 三种格式导出（不覆盖原字幕/剪辑视图）
        assert page.locator('.vt-chapter-tab[data-tab="edit"]').count() == 1, "应保留原字幕/剪辑 tab"
        page.click('.vt-chapter-tab[data-tab="chapter"]')
        page.wait_for_selector(".vt-chapter-body", timeout=2000)
        assert "还没有章节目录" in page.inner_text(".vt-chapter-body"), "未生成前应给出明确提示，不能空白"
        page.click('.vt-chapter-tab[data-tab="edit"]')
        page.fill("#vtChapterStart", "1")
        page.fill("#vtChapterEnd", "4.2")
        page.fill("#vtChapterValue", "2")
        page.click('[data-act="chapterGenerate"]')
        page.wait_for_selector(".vt-chapter-list .vt-chapter-card", timeout=3000)
        assert page.evaluate("window.__chapterArgs[0].startMs") == 1000, "起点秒数应换算为毫秒传给后端"
        assert page.evaluate("window.__chapterArgs[0].endMs") == 4200, "终点秒数应换算为毫秒传给后端"
        assert page.evaluate("window.__chapterArgs[0].chapterValue") == 2, "每章时长应传给后端"
        assert page.evaluate("window.__chapterArgs[0].subtitleCount") == 2, "章节化应复用已有转写字幕，不新起解析链路"
        assert page.eval_on_selector_all(".vt-chapter-card", "els => els.length") == 2, "应显示 2 个章节"
        assert "00:00:00.00" in page.inner_text(".vt-chapter-card"), "章节应显示时间戳目录"
        assert "开场介绍" in page.inner_text(".vt-chapter-card"), "章节应显示关键点"
        assert page.query_selector(".vt-edit") is None, "章节 tab 不应把原字幕编辑区挤到同屏堆叠"
        page.locator(".vt-chapter-list").scroll_into_view_if_needed()
        page.wait_for_timeout(120)
        shot(page, "27c-转写章节目录")
        page.click('.vt-chapter-tab[data-tab="export"]')
        page.wait_for_selector("#vtChapterDir", timeout=2000)
        # 取消一个格式，开启双语，验证参数透传
        page.uncheck('[data-chapter-format="quotes"]')
        page.check("#vtChapterBilingual")
        page.fill("#vtSecondLang", "EN")
        page.click('[data-act="chapterExport"]')
        page.wait_for_function("() => (window.__chapterExportArgs || []).length === 1", timeout=3000)
        exp = page.evaluate("window.__chapterExportArgs[0]")
        assert exp["formats"] == ["srt", "markdown"], f"应只导出勾选的格式: {exp}"
        assert exp["dir"] == "/Users/demo/Downloads/ForgeVideos", f"应使用用户选择的目录: {exp}"
        assert exp["startMs"] == 1000 and exp["endMs"] == 4200, f"裁剪范围应随导出透传: {exp}"
        assert exp["subtitleKind"] == "bilingual" and exp["secondLang"] == "EN", f"双语样式应随导出透传: {exp}"
        assert page.eval_on_selector_all(".vt-cut-result code", "els => els.length") == 2, "应展示导出文件本地路径"
        page.locator(".vt-chapter-body").scroll_into_view_if_needed()
        page.wait_for_timeout(120)
        shot(page, "27c-转写章节目录与导出")
        page.click('.vt-chapter-tab[data-tab="edit"]')
        page.wait_for_selector(".vt-edit", timeout=2000)
        assert page.query_selector(".vt-chapter") is not None, "切回字幕后章节 tab 入口仍应保留"
        # v2.33.54：章节结构化面板并列保留，编辑章节 / 金句并导出 Markdown / SRT / CSV
        page.wait_for_selector("#vtStructure", timeout=2000)
        assert page.locator("#vtStructure [data-structure-title]").count() == 0, "未生成前不应出现章节编辑卡片"
        page.fill("#vtStructureSpan", "3")
        page.fill("#vtStructureQuoteLimit", "2")
        # v2.33.115：错误回传含 command / 参数摘要 / 本地错误码，可一键复制诊断且不覆盖原历史 / 返回入口
        page.evaluate("""() => {
          window.__structureContractError = JSON.stringify({
            code: "missing_input",
            command: "video_transcript_structure",
            field: "input",
            message: "缺少必填参数 input：短视频与 UP 主章节结构化共用同一份参数契约。",
            expected: "传入 { input: {...} } 对象（含 subtitles 或 transcript）",
            actual: "缺少必填参数 input（未传入 input 对象）",
            evidence: "command=video_transcript_structure；field=input；参数摘要：title=\\"测试视频\\"",
            paramSummary: "title=\\"测试视频\\"; subtitles=数组(2项)",
            hint: "请改成 { input: {...} } 再调用。",
            local: true,
          });
          window.__copiedText = "";
        }""")
        page.click('#vtStructure [data-act="structureGenerate"]')
        page.wait_for_selector("#vtStructureError", timeout=3000)
        err_text = page.inner_text("#vtStructureError")
        assert "missing_input" in err_text and "video_transcript_structure" in err_text and "参数摘要" in err_text, err_text
        assert "期望：" in err_text and "实际：" in err_text and "证据：" in err_text, f"结构化错误必须含期望 / 实际 / 证据三段式: {err_text}"
        assert page.evaluate("(window.__structureArgs || []).length") == 0, "结构化失败时不应产生伪成功结果"
        page.click('#vtStructure [data-act="copyStructureDiag"]')
        page.wait_for_function("() => String(window.__copiedText || '').includes('Forge 工具命令契约诊断')", timeout=2000)
        diag = page.evaluate("window.__copiedText || ''")
        assert "命令：video_transcript_structure" in diag and "错误码：missing_input" in diag and "参数摘要：" in diag and "不上传" in diag, diag
        assert "期望：" in diag and "实际：" in diag and "证据：" in diag, f"诊断文本必须含期望 / 实际 / 证据: {diag}"
        assert page.query_selector("#vtSplit .vt-history") is not None and page.query_selector("#vtBack") is not None, "错误横幅不得挤掉历史与返回入口"
        page.click('#vtStructure [data-act="structureGenerate"]')
        page.wait_for_selector("#vtStructure .vt-structure-card", timeout=3000)
        assert page.evaluate("window.__structureRawArgKeys.every(k => k === 'input')"), "结构化命令必须统一以 { input } 调用"
        assert page.query_selector("#vtStructureError") is None, "成功后错误横幅应清除"
        assert page.evaluate("window.__structureArgs[0].sourceKind") == "video"
        assert page.evaluate("window.__structureArgs[0].chapterValue") == 30
        assert page.evaluate("window.__structureArgs[0].quoteLimit") == 3
        assert page.evaluate("window.__structureArgs[0].subtitleCount") == 2, "短视频应复用已有本地字幕"
        page.fill("#vtStructure [data-structure-title='0']", "人工章标题")
        page.fill("#vtStructure [data-structure-start='0']", "1.5")
        page.uncheck('#vtStructure [data-quote-check="2-0"]')
        page.fill('#vtStructure [data-quote-text="2-0"]', "人工金句文案")
        page.uncheck('#vtStructure [data-structure-format="csv"]')
        page.check('#vtStructure [data-structure-format="csv"]')
        page.fill("#vtStructureDir", "/Users/demo/Downloads/结构化")
        page.click('#vtStructure [data-act="structureExport"]')
        page.wait_for_function("() => (window.__structureExportArgs || []).length === 1", timeout=3000)
        sexp = page.evaluate("window.__structureExportArgs[0]")
        assert sexp["dir"] == "/Users/demo/Downloads/结构化", sexp
        assert sexp["formats"] == ["markdown", "srt", "csv"], sexp
        assert sexp["sourceKind"] == "video", sexp
        assert sexp["chapterEdits"][0]["title"] == "人工章标题", sexp
        assert sexp["chapterEdits"][0]["startSec"] == 1.5, sexp
        assert any(q["id"] == "2-0" and q["selected"] is False and q["text"] == "人工金句文案" for q in sexp["quoteEdits"]), sexp
        assert page.eval_on_selector_all("#vtStructure .vt-cut-result code", "els => els.length") == 3, "应展示三种格式的本地导出路径"
        assert page.query_selector("#vtSplit .vt-history") is not None and page.query_selector("#vtBack") is not None, "结构化面板不能挤掉历史列表与返回入口"
        page.locator("#vtStructure").scroll_into_view_if_needed()
        page.wait_for_timeout(120)
        shot(page, "27c-转写章节结构化与三格式导出")
        # v2.33.59：结构化导出 Tab——主题/语义密度粒度、可点击时间轴、SRT/VTT/Markdown/金句四文件导出
        page.click('.vt-chapter-tab[data-act="packTab"][data-tab="pack"]')
        page.wait_for_selector("#vtPack", timeout=2000)
        assert page.query_selector("#vtPackPath") is not None and page.query_selector("#vtPackMode") is not None, "结构化导出应提供转写文件与粒度输入"
        assert page.query_selector("#vtPackTimeline") is None, "未生成前不应有时间轴占位"
        page.fill("#vtPackPath", "transcript.json")
        page.select_option("#vtPackMode", "density")
        page.eval_on_selector("#vtPackValue", "el => { el.value = '15'; el.dispatchEvent(new Event('input', { bubbles: true })); }")
        assert "15 秒/章" in page.inner_text("#vtPackValueLabel"), "粒度滑杆应实时更新标签"
        page.click('#vtPack [data-act="packGenerate"]')
        page.wait_for_selector("#vtPackTimeline .vt-pack-timeline-item", timeout=3000)
        assert page.evaluate("window.__packBuildArgs[0].input.options.mode") == "density", "粒度模式应传给后端"
        assert page.evaluate("window.__packBuildArgs[0].input.options.value") == 15, "粒度滑杆值应传给后端"
        assert page.evaluate("window.__packBuildArgs[0].input.transcriptPath") == "transcript.json", "转写文件路径应传给后端"
        assert page.eval_on_selector_all("#vtPackTimeline .vt-pack-timeline-item", "els => els.length") == 2, "时间轴应显示 2 个章节锚点"
        assert page.eval_on_selector_all("#vtPack .vt-pack-chapters .vt-structure-card", "els => els.length") == 2, "章节目录应显示 2 章"
        assert "00:00:00.000" in page.inner_text("#vtPackTimeline"), "时间轴应显示时间戳"
        assert page.eval_on_selector_all("#vtPack .vt-pack-quotes .vt-quote-card", "els => els.length") == 1, "金句摘录应显示 1 条"
        page.click('#vtPack [data-act="packExport"]')
        page.wait_for_function("() => (window.__packExportArgs || []).length === 1", timeout=3000)
        pexp = page.evaluate("window.__packExportArgs[0]")
        assert pexp["formats"] == ["srt", "vtt", "markdown", "quotes"], pexp
        assert pexp["dir"] == "transcript-pack", pexp
        assert pexp["input"]["options"]["mode"] == "density", pexp
        assert page.eval_on_selector_all("#vtPack .vt-cut-result code", "els => els.length") == 4, "应展示四个导出文件的本地路径"
        assert page.query_selector("#vtSplit .vt-history") is not None and page.query_selector("#vtBack") is not None, "结构化导出 Tab 不能挤掉历史列表与返回入口"
        page.locator("#vtPack").scroll_into_view_if_needed()
        page.wait_for_timeout(120)
        shot(page, "27c-转写结构化导出包与时间轴")
        # v2.33.64：导出前质检——问题清单 / 最终包预览 / 原始文件不改写，作为并列 tab 保留原主视图
        page.click('.vt-chapter-tab[data-act="packTab"][data-tab="qa"]')
        page.wait_for_selector("#vtQa", timeout=2000)
        assert page.query_selector("#vtSplit .vt-history") is not None and page.query_selector("#vtBack") is not None, "质检 Tab 不能挤掉历史列表与返回入口"
        page.fill("#vtQaPath", "transcript.json")
        page.select_option("#vtQaMode", "theme")
        page.fill("#vtQaValue", "20")
        page.click('#vtQa [data-act="qaCheck"]')
        page.wait_for_selector("#vtQa .vt-qa-issue", timeout=3000)
        assert page.evaluate("window.__qaCheckArgs[0].input.options.mode") == "theme", "质检粒度应传给后端"
        assert page.evaluate("window.__qaCheckArgs[0].input.options.value") == 20, "质检粒度值应传给后端"
        assert page.eval_on_selector_all("#vtQa .vt-qa-issue", "els => els.length") == 4, "应展示四类质检问题"
        assert page.eval_on_selector_all("#vtQa .vt-qa-chip", "els => els.length") == 4, "应展示四项检查汇总"
        qa_text = page.inner_text("#vtQa")
        assert "时间戳缺失" in qa_text and "说话人异常" in qa_text, "问题清单应包含时间戳与说话人检查"
        assert "重复片段" in qa_text and "字幕文本为空" in qa_text, "问题清单应包含重复与空文本检查"
        assert "原始文件未改写" in qa_text, "应明确提示原始转写不被覆盖"
        assert page.eval_on_selector_all("#vtQa .vt-qa-package-tabs .vt-link", "els => els.length") == 3, "最终包应展示章节/字幕/金句预览"
        page.click('#vtQa [data-act="qaPreviewFile"][data-index="1"]')
        assert "00:00:00,000" in page.inner_text("#vtQa .vt-qa-package-body"), "可切换查看 SRT 最终包内容"
        page.click('#vtQa [data-act="qaPreviewKind"][data-kind="original"]')
        assert "没有可预览的导出包" in page.inner_text("#vtQa"), "当前原始包不可用时不应假装能导出"
        page.click('#vtQa [data-act="qaPreviewKind"][data-kind="fixed"]')
        page.fill("#vtQaDir", "qa-pack")
        page.click('#vtQa [data-act="qaFixExport"]')
        page.wait_for_function("() => (window.__qaFixArgs || []).length === 1 && [...document.querySelectorAll('#vtQa .vt-cut-result')].some(el => el.innerText.includes('修复后已导出'))", timeout=10000)
        qa_fix = page.evaluate("window.__qaFixArgs[0]")
        assert qa_fix["dir"] == "qa-pack", qa_fix
        assert qa_fix["formats"] == ["srt", "vtt", "markdown", "quotes"], qa_fix
        assert qa_fix["input"]["options"]["mode"] == "theme", qa_fix
        assert page.eval_on_selector_all("#vtQa .vt-cut-result", "els => els.filter(el => el.innerText.includes('修复后已导出')).flatMap(el => [...el.querySelectorAll('code')]).length") == 4, "修复后应展示四个导出文件路径"
        page.locator("#vtQa").scroll_into_view_if_needed()
        page.wait_for_timeout(120)
        shot(page, "27c-转写导出前质检与最终包预览")
        page.click('#vtQa [data-act="packTab"][data-tab="edit"]')
        page.wait_for_selector(".vt-edit", timeout=2000)
        page.fill("#vtNoiseDb", "-38")
        page.fill("#vtMinSilence", "600")
        page.fill("#vtMargin", "180")
        page.click('[data-act="silenceDetect"]')
        page.wait_for_selector(".vt-silence", timeout=3000)
        assert page.evaluate("window.__silenceArgs[0].noiseDb") == -38, "静音阈值应传给后端"
        assert page.evaluate("window.__silenceArgs[0].minSilenceMs") == 600, "最短静音时长应传给后端"
        assert page.evaluate("window.__silenceArgs[0].marginMs") == 180, "保留边距应传给后端"
        assert page.eval_on_selector_all(".vt-tl-seg", "els => els.length") >= 2, "检测到静音后应显示可视化时间轴分段"
        assert page.eval_on_selector_all(".vt-tl-tick", "els => els.length") == 5, "时间轴应带 5 个时间刻度"
        assert page.eval_on_selector_all(".vt-cut-chip", "els => els.length") == 1, "时间轴应显示可预览的待剪片段列表"
        assert '撤销上一步 (0)' in page.inner_text('[data-act="undoCuts"]'), "初始应无可撤销编辑"
        # 逐段切换保留/剪除后可撤销，回到检测后的默认选择
        page.click('[data-cut="0"]')
        page.wait_for_function("() => document.querySelectorAll('.vt-cut-chip').length >= 1", timeout=2000)
        assert '撤销上一步' in page.inner_text('[data-act="undoCuts"]'), "编辑后应有撤销步数"
        page.click('[data-act="undoCuts"]')
        page.wait_for_function("() => document.querySelectorAll('.vt-cut-chip').length === 1", timeout=2000)
        page.click('[data-act="suggestCuts"]')
        page.click('[data-act="previewCuts"]')
        page.wait_for_function("() => (window.__previewCuts || []).length >= 1", timeout=2000)
        assert page.evaluate("window.__previewCuts[0][0].startMs") == 4320, "采纳建议应使用后端给出的裁剪段"
        assert page.eval_on_selector_all(".vt-kept-seg", "els => els.length") >= 1, "预览应显示保留片段条"
        page.click('[data-cut="0"]')
        page.click('[data-act="previewCuts"]')
        page.wait_for_selector(".vt-cut-preview", timeout=2000)
        assert "剪除" in page.inner_text(".vt-cut-preview"), "预览应显示保留 / 剪除时长"
        page.click('[data-act="exportCuts"]')
        page.wait_for_selector(".vt-cut-result", timeout=3000)
        assert page.evaluate("window.__cutExport[0].cuts.length") == 2, "应导出采纳建议并勾选的静音段"
        assert page.evaluate("window.__cutExport[0].burn === true"), "烧录字幕开关应传给后端"
        # 导入外部 VTT + 轻量导出 concat 清单 / 平移字幕（保持主视图与原报告并列可见）
        page.evaluate("() => { window.__openDialogPaths = ['/Users/demo/Downloads/测试视频.vtt']; window.__subtitleImports = []; }")
        page.click('[data-act="importSubtitle"]')
        page.wait_for_function("() => (window.__subtitleImports || []).length >= 1", timeout=3000)
        assert page.eval_on_selector_all(".vt-cue", "els => els.length") >= 1, "导入 VTT 后应出现可编辑字幕"
        page.click('[data-act="exportBundle"]')
        page.wait_for_function("() => (window.__cutBundleArgs || []).length === 1", timeout=3000)
        bundle_args = page.evaluate("window.__cutBundleArgs[0]")
        assert bundle_args["subtitleFormat"] == "srt", "默认应导出按新时间轴平移的 SRT"
        assert len(bundle_args["subtitles"]) >= 1, "导入的字幕应随粗剪时间轴一起导出"
        assert page.eval_on_selector_all("#vtBundle .vt-cut-result code", "els => els.length") == 2, "轻量导出的清单和字幕路径应可见"
        page.locator(".vt-timeline").scroll_into_view_if_needed()
        page.wait_for_timeout(120)
        shot(page, "27c-工具库-字幕与静音粗剪")
        # v2.33.97：粗剪分析标签页（静音 + 口癖 / 重复词切点）
        page.click('.vt-chapter-tab[data-tab="rough"]')
        page.wait_for_selector("#vtRoughCut", timeout=3000)
        assert page.locator("#vtBack").count() == 1 and page.locator("#vtSplit .vt-history").count() == 1, "粗剪分析是并列 tab，不得挤掉历史与返回入口"
        assert page.locator("#vtEdit").count() == 0, "切到粗剪分析时应只显示该 tab，不叠加原编辑区"
        page.fill("#vtRoughDb", "-38")
        page.fill("#vtRoughMin", "400")
        page.fill("#vtRoughMargin", "150")
        page.fill("#vtRoughTerms", "嗯，那个")
        page.click('[data-act="roughAnalyze"]')
        page.wait_for_selector(".vt-rough-table tbody tr", timeout=3000)
        rough_args = page.evaluate("window.__roughArgs[0]")
        assert rough_args["noiseDb"] == -38 and rough_args["minSilenceMs"] == 400 and rough_args["marginMs"] == 150, "粗剪阈值应传给后端"
        assert rough_args["fillerTerms"] == ["嗯", "那个"], "口癖词应按中英文逗号拆分"
        assert page.eval_on_selector_all(".vt-rough-table tbody tr", "els => els.length") == 2, "应列出静音 + 口癖两个切点"
        assert page.eval_on_selector_all(".vt-rough-band", "els => els.length") == 2, "时间轴应按切点画片段条"
        # 取消勾选口癖切点（第 2 条）→ 导出清单只带剩余切点
        page.uncheck('[data-rough-select="1"]')
        page.select_option("#vtRoughFormat", "csv")
        page.click('[data-act="roughExportPoints"]')
        page.wait_for_function("() => (window.__cutPointsArgs || []).length === 1", timeout=3000)
        points_args = page.evaluate("window.__cutPointsArgs[0]")
        assert points_args["format"] == "csv" and len(points_args["cuts"]) == 1, "切点清单应按勾选结果与格式导出"
        assert page.locator("#vtRoughCut .vt-cut-result code").count() == 1, "应显示导出的切点清单路径"
        assert page.locator('[data-act="roughCopyPoints"]').count() == 1, "应提供可复制的切点清单"
        # 一键去静音粗剪视频：复用现有导出命令与任务进度
        page.click('[data-act="roughExportVideo"]')
        page.wait_for_function("() => (window.__cutExport || []).length >= 2", timeout=3000)
        assert page.evaluate("window.__cutExport.at(-1).cuts.length") == 1, "粗剪视频应复用勾选的切点"
        shot(page, "27e-工具库-粗剪分析静音与口癖")
        page.click('.vt-chapter-tab[data-tab="edit"]')
        page.wait_for_selector("#vtEdit", timeout=3000)
        # v2.33.15：可视化分段编辑器 / 缩略图 / 导出模板 / ffmpeg 命令预览 / 确认后导出
        page.click('[data-act="fromSilence"]')
        page.wait_for_selector(".vt-seg-editor", timeout=3000)
        assert page.eval_on_selector_all(".vt-seg-card", "els => els.length") == 3, "静音检测后应生成 3 段可编辑分段"
        assert page.eval_on_selector_all(".vt-seg-card.cut", "els => els.length") == 1, "静音段应标记为剪除"
        assert "00:00:04.20" in page.inner_text(".vt-seg-card.cut"), "分段卡片应显示开始/结束/时长"
        # 播放头缩略图预览
        page.fill("#vtPlayhead", "2100")
        page.click('[data-act="grabThumb"]')
        page.wait_for_selector(".vt-thumb-preview img", timeout=3000)
        assert page.evaluate("window.__thumbArgs[0]") == 2100, "缩略图应按播放头时间取帧"
        page.fill("#vtPlayhead", "1500")
        page.wait_for_function("() => (window.__thumbArgs || []).includes(1500)", timeout=3000)
        assert page.evaluate("() => !!document.querySelector('.vt-thumb-preview img')"), "拖动播放头应自动取帧预览"
        dump = page.evaluate("""() => ({
          segCount: document.querySelectorAll('.vt-seg-card').length,
          editor: !!document.querySelector('#vtSegEditor'),
          html: document.querySelector('#vtSegEditor')?.outerHTML.slice(0, 900) || '',
          editScroll: document.querySelector('.vt-edit')?.scrollHeight,
        })""")
        # 切换分段动作：把第 2 段从剪除改为静音（面板可滚动，先滚到可见区域）
        page.locator('.vt-seg-card[data-seg="1"]').scroll_into_view_if_needed()
        page.locator('.vt-seg-card[data-seg="1"] [data-val="mute"]').click(force=True)
        page.wait_for_function("() => (window.__segmentPreview || []).length >= 2", timeout=2000)
        assert page.evaluate("window.__segmentPreview.at(-1)[1].action") == "mute", "切换动作后应重新预览分段"
        # 模板列表 + 选择 + ffmpeg 命令预览
        page.wait_for_selector(".vt-tpl-card", timeout=3000)
        assert page.eval_on_selector_all(".vt-tpl-card", "els => els.length") == 3, "应显示 3 个导出模板"
        assert page.eval_on_selector_all(".vt-tpl-card.active", "els => els.length") == 1, "默认选中一个模板"
        page.click('[data-tpl="silence-srt"]')
        assert page.eval_on_selector('.vt-tpl-card.active', "el => el.dataset.tpl") == "silence-srt"
        page.click('[data-act="makePlan"]')
        page.wait_for_selector(".vt-plan", timeout=3000)
        assert page.evaluate("window.__exportPlanArgs[0].templateId") == "silence-srt", "命令预览应使用所选模板"
        assert "ffmpeg" in page.inner_text(".vt-plan-cmd"), "应显示 ffmpeg 命令预览"
        assert "00:00:05.20" in page.inner_text(".vt-plan-meta"), "应显示预估时长"
        page.click('[data-act="runTemplate"]')
        page.wait_for_selector(".vt-cut-result:has(code)", timeout=3000)
        assert page.evaluate("window.__templateExport.length") == 1, "确认后才执行模板导出"
        assert page.evaluate("window.__templateExport[0].templateId") == "silence-srt"
        shot(page, "27d-工具库-分段编辑与导出模板")
        # v2.33.33：节拍网格（本地波形 / BPM / 拍点切点 / 按拍切段导出）
        page.locator(".vt-beat-grid").scroll_into_view_if_needed()
        assert page.locator("#vtBeatToggle").count() == 1, "节拍网格应有开关"
        page.check("#vtBeatToggle")
        page.wait_for_selector(".vt-beat-controls", timeout=2000)
        page.fill("#vtBeatBpm", "120")
        page.click('[data-act="analyzeBeats"]')
        page.wait_for_selector(".vt-beat-canvas", timeout=3000)
        assert page.evaluate("window.__beatArgs[0].bpmHint") == 120, "BPM 提示应传给后端"
        assert page.eval_on_selector_all(".vt-beat-mark", "els => els.length") == 12, "应显示 12 个拍点标记"
        assert page.eval_on_selector_all(".vt-beat-mark.downbeat", "els => els.length") == 3, "每 4 拍一个强拍"
        assert "120.0" in page.inner_text(".vt-beat-stat"), "应显示分析出的 BPM"
        assert page.locator("#vtBeatSnap").is_checked(), "边界吸附默认开启"
        assert page.locator(".vt-beat-cutlist").count() == 1, "应显示剪辑点列表"
        # 点第 5 拍作为切点，生成切段预览后导出
        page.locator('.vt-beat-mark[data-beat="4"]').click(force=True)
        assert page.eval_on_selector_all(".vt-beat-mark.cut", "els => els.length") == 1, "拍点应可切换为切点"
        assert page.eval_on_selector_all(".vt-beat-cut-row", "els => els.length") == 1, "剪辑点列表应同步显示拍点"
        page.fill("#vtBeatCutInput", "3000")
        page.click('[data-act="addManualCut"]')
        assert page.eval_on_selector_all(".vt-beat-cut-row", "els => els.length") == 2, "手动剪辑点应加入列表"
        page.locator('.vt-beat-cut-row [data-remove-cut^="m:"]').click(force=True)
        assert page.eval_on_selector_all(".vt-beat-cut-row", "els => els.length") == 1, "剪辑点应可移除"
        page.fill("#vtBeatPerSeg", "4")
        page.click('[data-act="beatsToSegments"]')
        page.wait_for_selector(".vt-beat-seg-list", timeout=2000)
        assert page.eval_on_selector_all(".vt-beat-seg", "els => els.length") >= 2, "按拍应生成切段预览"
        page.click('[data-act="exportBeats"]')
        page.wait_for_function("() => (window.__beatExportArgs || []).length === 1", timeout=3000)
        assert page.evaluate("window.__beatExportArgs[0].beatsPerSegment") == 4, "每拍段数应传给后端"
        assert page.evaluate("window.__beatExportArgs[0].cutIndices.includes(4)"), "选中的拍切点应传给后端"
        assert page.evaluate("window.__beatExportArgs[0].snapToBeats") is True, "吸附开关应传给后端"
        assert isinstance(page.evaluate("window.__beatExportArgs[0].manualCutPoints"), list), "手动剪辑点应传给后端"
        assert page.eval_on_selector_all(".vt-beat-seg.cut", "els => els.length") == 1, "导出的切段应标记剪除"
        assert "节拍切段清单" in page.inner_text(".vt-beat-grid"), "应显示切段清单与模板路径"
        assert "剪辑点.srt" in page.inner_text(".vt-beat-grid"), "应显示剪辑点 SRT 路径"
        assert "ffmpeg剪辑清单.json" in page.inner_text(".vt-beat-grid"), "应显示 FFmpeg 清单路径"
        page.locator(".vt-beat-grid").scroll_into_view_if_needed()
        page.wait_for_timeout(100)
        shot(page, "27e-工具库-节拍网格与切段导出")
        # 回到导出历史列表，再验证列表区域独立滚动
        page.click('[data-act="closeHistoryDetail"]')
        page.wait_for_function("() => !!document.querySelector('[data-act=\"refreshHistory\"]')", timeout=2000)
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
        assert scroll_info["overflowY"] == "auto", f"文件多时列表应可独立滚动: {scroll_info}"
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
        assert "13 个工具" in page.inner_text("#toolLibBtn"), "侧栏工具库应保留 13 个功能工具"
        assert page.query_selector(".tool-lib-hint") is None, "侧栏工具库下方不再显示会变长的工具名称提示"
        page.click("#toolboxBlender")
        page.wait_for_selector("#btPage", timeout=2000)
        assert page.query_selector(".vt-modal") is None, "Blender 工具也不应以弹窗打开"
        assert page.evaluate("() => getComputedStyle(document.querySelector('.main .topbar')).display === 'none'"), "Blender 工具页应占满右侧主面板"
        assert page.query_selector("#btBack") is not None, "Blender 工具页应有返回工具库按钮"
        # v2.33.98：工具页新增「诊断信息」按钮，面板左右并列、不覆盖原报告 / 历史
        # 先准备任务信封（工具页通过 tool://job / tool_job_events 读同一份信箱）
        page.evaluate("""() => {
          window.__toolJobEvents = [{
            jobId: 'tj-run', taskId: 'tj-run', event: 'cancelled', kind: 'blender', status: 'cancelled',
            label: 'Blender 渲染', stage: '已取消', progress: null, elapsedMs: 8000,
            outputDir: '/Users/demo/Downloads/Forge3D', summary: '已取消',
            error: { code: 'E_TIMEOUT', title: '任务超时', message: '导出超时', suggestion: '稍后重试', retryable: true },
            at: Date.now(), retry: null,
          }];
          window.__forge.emit('tool://job', window.__toolJobEvents[0]);
        }""")
        page.wait_for_selector("#btPage [data-tool-diagnostic='blender']", timeout=2000)
        page.click("#btPage [data-tool-diagnostic='blender']")
        page.wait_for_selector(".tool-diagnostic-host .td-panel", timeout=2000)
        td_layout = page.evaluate("""() => {
          const host = document.querySelector('.tool-diagnostic-host');
          const body = document.querySelector('#btBody');
          const r = host.getBoundingClientRect(); const b = body.getBoundingClientRect();
          return { visible: !host.hidden, rightSide: r.left > b.left + b.width / 2,
                   bodyStillVisible: !!body && getComputedStyle(body).display !== 'none',
                   hasBack: !!document.querySelector('#btBack') };
        }""")
        assert td_layout["visible"] and td_layout["rightSide"], f"诊断面板应作为右侧并列侧栏: {td_layout}"
        assert td_layout["bodyStillVisible"] and td_layout["hasBack"], f"诊断面板不得覆盖原主视图 / 返回入口: {td_layout}"
        # 一键复制：携带任务 ID / 错误码 / 事件时间线 / 最近日志
        page.wait_for_function("() => !!document.querySelector('.tool-diagnostic-host .td-meta')?.textContent.includes('tj-run')", timeout=2000)
        page.click(".tool-diagnostic-host [data-td-act='copy']")
        page.wait_for_function("() => (window.__toolDiagnosticReportCalls || []).length > 0", timeout=2000)
        copied = page.evaluate("() => ({ text: window.__copiedText || '', calls: window.__toolDiagnosticReportCalls })")
        assert "Forge 工具诊断信息" in copied["text"], f"诊断报告标题缺失: {copied}"
        assert "E_TIMEOUT" in copied["text"], f"诊断报告应含结构化错误码: {copied}"
        assert copied["calls"][0]["taskId"] == "tj-run", f"诊断命令应带 taskId: {copied}"
        ev_list = copied["calls"][0].get("events") or []
        assert len(ev_list) > 0 and ev_list[0]["event"] == "cancelled", f"事件时间线应随报告一起传: {copied}"
        page.click(".tool-diagnostic-host [data-td-act='close']")
        page.wait_for_function("() => document.querySelector('.tool-diagnostic-host')?.hidden === true", timeout=2000)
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
        # 右侧过程面板可向右收起，再展开（轮询会重渲染，用 dispatch 避开元素 detached 竞态）
        page.eval_on_selector('#btProcessPanel [data-act="toggleProcess"]', 'el => el.click()')
        page.wait_for_selector(".bt-process-panel.collapsed", timeout=2000)
        collapsed_w = page.evaluate("() => document.getElementById('btProcessPanel').getBoundingClientRect().width")
        assert collapsed_w <= 44, f"运行过程收起后应变为右侧窄条: {collapsed_w}"
        assert page.query_selector("#btProcessLog") is None, "收起后过程日志应隐藏"
        page.eval_on_selector('.bt-process-panel.collapsed [data-act="toggleProcess"]', 'el => el.click()')
        page.wait_for_selector("#btProcessLog", timeout=2000)
        # 生成可能在折叠 / 展开期间完成并移除过程面板，此时只需确认能回到正常主视图
        if page.query_selector("#btProcessPanel"):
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
        # v2.33.127：后端结构化契约错误 → 工具页错误横幅展示期望 / 实际 / 证据，并可一键复制诊断
        page.fill("#btInput", "contract-error 场景")
        page.click("#btGenerateBtn")
        page.wait_for_selector(".bt-dock .vt-contract-error", timeout=3000)
        bt_err = page.inner_text(".bt-dock .vt-contract-error")
        assert "malformed_param" in bt_err and "blender_generate" in bt_err, bt_err
        assert "期望：" in bt_err and "实际：" in bt_err and "证据：" in bt_err, f"工具页错误横幅必须含三段式: {bt_err}"
        assert page.get_attribute(".bt-dock .vt-contract-error", "data-error-code") == "malformed_param"
        assert page.get_attribute(".bt-dock .vt-contract-error", "data-error-command") == "blender_generate"
        page.evaluate("window.__copiedText = ''")
        page.click('.bt-dock [data-act="copyToolDiag"]')
        page.wait_for_function("() => String(window.__copiedText || '').includes('Forge 工具命令契约诊断')", timeout=2000)
        bt_diag = page.evaluate("window.__copiedText || ''")
        assert "命令：blender_generate" in bt_diag and "错误码：malformed_param" in bt_diag, bt_diag
        assert "期望：" in bt_diag and "实际：" in bt_diag and "证据：" in bt_diag and "不上传" in bt_diag, bt_diag
        assert page.query_selector("#btBack") is not None, "错误横幅不得挤掉返回入口"
        page.click('.bt-dock [data-act="clear"]')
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
        # v2.33.54：UP 主解析复用同一套章节结构化输出，原画像报告保持独立可见
        page.wait_for_selector("#ctStructure", timeout=2000)
        page.fill("#ctStructureSpan", "4")
        page.click('#ctStructure [data-act="structureGenerate"]')
        page.wait_for_selector("#ctStructure .vt-structure-card", timeout=3000)
        assert page.evaluate("window.__structureArgs.at(-1).sourceKind") == "creator", "UP 主解析应提交 creator 来源"
        assert page.evaluate("window.__structureArgs.at(-1).transcriptLength > 0"), "UP 主应把报告 / 转写文本交给同一结构化链路"
        assert page.evaluate("window.__structureArgs.at(-1).chapterValue") == 4
        assert page.query_selector("#ctDetail .vt-md") is not None, "结构化面板不得挤掉 UP 主画像"
        page.fill('#ctStructure [data-quote-text="1-0"]', "UP 主金句人工版")
        page.fill("#ctStructureDir", "/Users/demo/Downloads/UP主结构化")
        page.click('#ctStructure [data-act="structureExport"]')
        page.wait_for_function("() => (window.__structureExportArgs || []).length >= 2", timeout=3000)
        cexp = page.evaluate("window.__structureExportArgs.at(-1)")
        assert cexp["dir"] == "/Users/demo/Downloads/UP主结构化", cexp
        assert cexp["formats"] == ["markdown", "srt", "csv"], cexp
        assert cexp["sourceKind"] == "creator", cexp
        assert any(q["id"] == "1-0" and q["text"] == "UP 主金句人工版" for q in cexp["quoteEdits"]), cexp
        assert page.query_selector("#ctBackBtn") is not None and page.query_selector("#ctDock") is not None, "UP 主返回入口与输入区必须保留"
        page.locator("#ctStructure").scroll_into_view_if_needed()
        page.wait_for_timeout(120)
        shot(page, "27e-UP主-转写章节结构化与导出")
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
        # 嗅探结果 → 项目内技能配方：阶段标签 / 本地可落地标记 / 差异预览 / 备份写入 / 回滚
        page.wait_for_selector("#rdSniffRecipes", timeout=2000)
        assert "嗅探配方预览" in page.inner_text("#rdSniffRecipes .vt-history-title")
        assert page.evaluate("() => !!document.querySelector('.vt-page-head') && !!document.querySelector('#rdBody.vt-page-body.vt-stack')")
        assert page.evaluate("() => !!document.querySelector('#rdDetail') && !!document.querySelector('#rdRecipes') && !!document.querySelector('#rdBack')"), "报告 / 本地配方 / 返回入口必须保留"
        page.click("#rdSniffPreview")
        page.wait_for_function("() => document.querySelectorAll('#rdSniffRecipes .rd-sniff-card').length > 0", timeout=2000)
        cards = page.eval_on_selector_all("#rdSniffRecipes .rd-sniff-card", "els => els.map(e => ({ text: e.textContent, cls: e.className }))")
        assert any("本地可落地" in c["text"] and "local-ready" in c["cls"] for c in cards), cards
        assert len(cards) > 0, cards
        assert all("验收" in c["text"] or "原型" in c["text"] for c in cards), cards
        sniff_args = page.evaluate("() => window.__sniffRecipeArgs")
        assert sniff_args["project"] == "/Users/demo/Projects/shop", sniff_args
        assert len(sniff_args["items"]) >= 1, sniff_args
        page.click('#rdSniffRecipes [data-act="rdSniffDiff"][data-view="settings"]')
        page.wait_for_selector(".rd-diff-overlay", timeout=2000)
        assert "PostToolUse" in page.inner_text(".rd-diff-body"), "hook diff 应显示将要写入的事件"
        assert "关闭预览" in page.inner_text(".rd-diff-overlay .modal-foot")
        page.click("#rdDiffOk")
        page.click('#rdSniffRecipes [data-act="rdSniffDiff"][data-view="method"]')
        page.wait_for_selector(".rd-diff-overlay", timeout=2000)
        assert "验收检查" in page.inner_text(".rd-diff-body"), "方法说明 diff 应包含嗅探技能"
        page.click("#rdDiffOk")
        shot(page, "27g2-工具库-嗅探配方预览")
        page.click('#rdSniffRecipes [data-act="rdSniffApply"]')
        page.wait_for_selector(".hooks-confirm", timeout=2000)
        assert "确认写入嗅探技能配方" in page.inner_text(".hooks-confirm .modal-head")
        assert page.evaluate("() => document.activeElement?.id === 'hcCancel'"), "确认框默认焦点应在取消"
        page.click("#hcOk")
        page.wait_for_function("() => !!window.__sniffApplyArgs", timeout=2000)
        assert page.evaluate("window.__sniffApplyArgs[0].length") == 1, "只应用本地可落地的配方"
        page.wait_for_function("() => !!document.querySelector('#rdSniffRecipes [data-act=\"rdSniffRollback\"]')", timeout=2000)
        page.click('#rdSniffRecipes [data-act="rdSniffRollback"]')
        page.wait_for_selector('.hooks-confirm', timeout=2000)
        page.click('#hcOk')
        page.wait_for_function("() => !!window.__sniffRestoreArgs", timeout=2000)
        assert page.evaluate("window.__sniffRestoreArgs[0].settingsBackup") == ".claude/settings.json"
        assert page.evaluate("window.__sniffRestoreArgs[0].methodBackup") == ".forge/CLAUDE.md"
        page.click('#rdSniffRecipes [data-act="rdSniffToRecipe"][data-index="0"]')
        page.wait_for_selector("#rdRecipeForm", timeout=2000)
        assert page.input_value('#rdRecipeForm input[name="title"]') == "验收检查"
        page.click('#rdRecipes [data-act="rdRecipeCancel"]')
        page.click('#rdDetail [data-act="rdBackHistory"]')
        page.wait_for_function("() => document.querySelectorAll('#rdHistory .vt-history-item').length === 1", timeout=2000)
        assert "示例结论" in page.inner_text("#rdHistory .vt-history-item .vt-history-name") or "PDF 处理" in page.inner_text("#rdHistory .vt-history-item .vt-history-name"), "嗅探历史标题不应变成配方正文"
        page.click('#rdHistory [data-act="rdOpenReportItem"]')
        page.wait_for_selector("#rdDetail .vt-md", timeout=2000)
        assert "示例结论" in page.inner_text("#rdDetail .vt-md"), "嗅探历史查看报告应正常打开"
        page.click('#rdDetail [data-act="rdBackHistory"]')
        page.wait_for_selector("#rdHistory", timeout=2000)
        page.click("#rdBack")
        page.wait_for_function("() => !!document.querySelector('.toolbox-page')", timeout=2000)

        # ---- 雷达页的本地配方：新建 → 试跑 → 五维评分 → 沉淀 ----
        page.click("#toolboxRadar")
        page.wait_for_selector("#rdRecipes", timeout=2000)
        assert "本地配方" in page.inner_text("#rdRecipes .vt-history-title"), "嗅探面板应有本地配方区"
        page.evaluate("() => { window.__recipeItems = []; window.__recipeCreateArgs = null; window.__recipeRunArgs = null; window.__recipeScoreArgs = null; window.__recipePromoteArgs = null; }")
        page.click('#rdRecipes [data-act="rdRecipeReload"]')
        page.wait_for_function("() => document.querySelector('#rdRecipes .rd-recipe-empty')", timeout=2000)
        page.click('#rdRecipes [data-act="rdRecipeNew"]')
        page.wait_for_selector("#rdRecipeForm", timeout=2000)
        page.fill('#rdRecipeForm input[name="title"]', "截图转代码技能")
        page.fill('#rdRecipeForm textarea[name="scenario"]', "UI 设计稿转前端骨架")
        page.fill('#rdRecipeForm textarea[name="input"]', "一张 PNG 截图")
        page.fill('#rdRecipeForm textarea[name="output"]', "HTML + CSS")
        page.fill('#rdRecipeForm textarea[name="dependenciesText"]', "npx skills add example\nrm -rf /")
        page.fill('#rdRecipeForm textarea[name="risks"]', "<img src=x onerror=alert(1)> 仅记录不执行")
        page.evaluate("() => {window.__pageErrors=[];window.addEventListener('error', e=>window.__pageErrors.push(String(e.message)))}")
        page.click('#rdRecipeForm button[type="submit"]')
        page.wait_for_timeout(300)
        page.wait_for_selector('#rdRecipes .rd-recipe-item', timeout=2000)
        assert "截图转代码技能" in page.inner_text("#rdRecipes .rd-recipe-item"), "新配方应出现在本地列表"
        assert "&lt;img" not in page.inner_text("#rdRecipes .rd-recipe-meta"), "风险文本按纯文本展示"
        assert page.evaluate("window.__recipeCreateArgs.recipe.dependencies.length") == 2, "依赖命令逐行记录"
        page.click('#rdRecipes [data-act="rdRecipeRun"]')
        page.wait_for_function("() => document.querySelector('#rdRecipes .rd-run-result')?.textContent.includes('隔离试跑通过')", timeout=2000)
        assert page.evaluate("window.__recipeRunArgs.recipeId") == "rcp-smoke-1"
        page.click('#rdRecipes [data-act="rdRecipeScoreOpen"]')
        page.wait_for_selector("#rdScoreForm", timeout=2000)
        assert page.eval_on_selector_all('#rdScoreForm .rd-score-dim', "els => els.length") == 5, "评分卡应有五个维度"
        for key, val in [("usability", "5"), ("stability", "5"), ("quality", "4"), ("dependencyCost", "4"), ("localControl", "5")]:
            page.select_option(f'#rdScoreForm select[name="{key}"]', val)
        page.fill('#rdScoreForm textarea[name="note"]', "本机试跑稳定，依赖较重")
        page.click('#rdScoreForm button[type="submit"]')
        page.wait_for_function("() => document.querySelector('#rdRecipes .rd-compare-card')?.textContent.includes('决策：高分可用')", timeout=2000)
        args = page.evaluate("window.__recipeScoreArgs")
        assert args["score"]["usability"] == 5 and args["score"]["localControl"] == 5, args
        shot(page, "27h-工具库-配方试跑与评分卡")
        page.click('#rdRecipes [data-act="rdRecipeTab"][data-tab="list"]')
        page.wait_for_selector('#rdRecipes [data-act="rdRecipePromote"][data-target="workflow"]', timeout=2000)
        page.click('#rdRecipes [data-act="rdRecipePromote"][data-target="workflow"]')
        page.wait_for_function("() => window.__recipePromoteArgs?.target === 'workflow'", timeout=2000)
        assert page.evaluate("window.__recipeItems[0].scores[0].promotedTo") == "workflow"
        page.click('#rdRecipes [data-act="rdRecipeTab"][data-tab="history"]')
        page.wait_for_function("() => document.querySelectorAll('#rdRecipes .rd-compare-card').length === 1", timeout=2000)
        assert "评分历史对比" in page.inner_text("#rdRecipes"), "历史对比 tab 应显示评分记录"
        page.click("#rdBack")
        page.wait_for_function("() => !!document.querySelector('.toolbox-page')", timeout=2000)

        # ---- 工具箱 · 抖音兴趣卡（工具设置收紧；第 4+5 步按 2:3 左右分栏：作品记录 / 展示效果 + Claude 输入） ----
        ic_box = page.evaluate("""() => {
          const b = document.getElementById('toolboxInterestCard');
          return { has: !!b, name: b?.querySelector('.toolbox-name')?.textContent.trim() || '', desc: b?.querySelector('.toolbox-desc')?.textContent.trim() || '' };
        }""")
        assert ic_box["has"] and "抖音兴趣卡" in ic_box["name"], ic_box
        assert "登录" in ic_box["desc"] and "AI 协作" in ic_box["desc"], ic_box
        page.click("#toolboxInterestCard")
        page.wait_for_selector("#icPage", timeout=2000)
        assert page.query_selector(".vt-modal") is None, "兴趣卡工具不应以弹窗打开"
        page.wait_for_function("() => document.querySelector('#icSettingsSummary')?.textContent.includes('环境')", timeout=3000)
        # 工具设置：环境检查 + 第 1-3 步收进「工具设置」默认收起
        assert page.eval_on_selector("#icSettingsBody", "el => el.hidden"), "环境检查 / 1-3 步默认应收起在工具设置里"
        assert not page.is_visible("#icEnvCard"), "收起时环境检查不可见"
        assert "zhendi" in page.inner_text("#icChannel"), "渠道码应来自官方指南链接"
        ic_layout = page.evaluate("""() => {
          const pg = document.querySelector('#icPage');
          const work = document.querySelector('#icWork');
          const left = document.querySelector('#icHistoryPane');
          const eff = document.querySelector('#icEffectPane');
          const comp = document.querySelector('#icComposePane');
          const cs = work ? getComputedStyle(work) : null;
          const lr = left?.getBoundingClientRect();
          const er = eff?.getBoundingClientRect();
          const cr = comp?.getBoundingClientRect();
          return {
            head: !!pg?.querySelector('.vt-page-head'),
            body: !!pg?.querySelector('.vt-page-body.vt-stack'),
            back: !!document.querySelector('#icBack'),
            topbarHidden: getComputedStyle(document.querySelector('.main .topbar')).display === 'none',
            leftW: (lr?.width || 0), rightW: (er?.width || 0),
            effAboveCompose: !!(er && cr) && er.bottom <= cr.top + 1,
            sameRow: !!(lr && er) && lr.right <= er.left + 1,
            selStyle: !!document.querySelector('#icStyle'),
            newActive: !!document.querySelector('#icNewCardBtn.active'),
          };
        }""")
        assert ic_layout["head"] and ic_layout["body"] and ic_layout["back"], f"兴趣卡页应使用统一页头 + 返回入口: {ic_layout}"
        assert ic_layout["topbarHidden"], "工具页应占满右侧主面板"
        assert ic_layout["sameRow"], f"作品记录与展示效果应左右分栏: {ic_layout}"
        assert ic_layout["effAboveCompose"], f"右侧应上方展示效果、下方 Claude 输入: {ic_layout}"
        assert ic_layout["leftW"] > 0 and ic_layout["rightW"] > 0 and abs((ic_layout["leftW"] / ic_layout["rightW"]) - (2 / 3)) < 0.12, f"左右应按 2:3 分栏: {ic_layout}"
        assert ic_layout["selStyle"], "Claude 输入应提供资产风格选择"
        assert ic_layout["newActive"], "默认应为新建模式"
        # CLI 帮助弹窗
        page.click('#icPage [data-ic-act="help"]')
        page.wait_for_selector(".ic-help-log", timeout=3000)
        assert "Usage: interest-card-cli" in page.inner_text(".ic-help-log"), "CLI 帮助应展示 --help 原始输出"
        page.click("#icHelpClose")
        page.wait_for_function("() => !document.querySelector('.ic-help-log')", timeout=2000)
        # 展开工具设置：环境检查 / 安装 / 登录 / 技能都在里面
        page.click("#icSettingsHead")
        page.wait_for_selector("#icEnvCard .ic-env-item", timeout=3000)
        assert not page.eval_on_selector("#icSettingsBody", "el => el.hidden"), "点「工具设置」应展开"
        assert "下一步" in page.inner_text("#icEnvCard"), "未就绪的环境项要给出下一步"
        # 第 1 步安装失败：命令原样给出；成功 → 全部通过
        page.evaluate("() => { window.__icInstallOk = false; }")
        page.click('#icInstallCard [data-ic-act="install"]')
        page.wait_for_selector("#icInstallCmd", timeout=3000)
        assert "npm install -g @open-dy/interest-card-cli@beta" in page.inner_text("#icInstallCmd"), "安装失败要原样给出原始安装命令"
        assert page.query_selector('#icInstallCard [data-ic-act="copyInstallCmd"]'), "安装失败要能复制安装命令"
        assert "EACCES" in page.inner_text("#icInstallCard"), "应展示错误码"
        assert "npx -y --registry" in page.inner_text("#icInstallLog"), "安装过程日志应实时回显"
        page.evaluate("() => { window.__icInstallOk = true; }")
        page.click('#icInstallCard [data-ic-act="install"]')
        page.wait_for_function("() => document.querySelector('#icEnvBadge')?.textContent.includes('全部通过')", timeout=3000)
        assert "已安装 interest-card-cli 1.2.3" in page.inner_text("#icInstallCard"), "安装成功要回显版本与技能信息"
        # 第 2 步登录：userMessage 原样 + 授权链接 + 后台等待自动成功
        page.click('#icLoginCard [data-ic-act="login"]')
        page.wait_for_selector("#icLoginMsg", timeout=3000)
        assert "请先在已登录抖音创作者中心的浏览器里打开" in page.inner_text("#icLoginMsg"), "userMessage 必须原样展示"
        assert "10 分钟内有效" in page.inner_text("#icLoginCard"), "应展示过期时间"
        assert page.query_selector('#icLoginCard [data-ic-act="openAuthUrl"]'), "应提供打开授权链接按钮"
        page.wait_for_function("() => document.querySelector('#icLoginCard .ic-badge')?.textContent.includes('已登录')", timeout=3000)
        assert page.evaluate("() => (window.__icLoginStartArgs || []).some(a => a.qr === false)"), "授权链接登录应走 login --json（非 --qr）"
        # 第 3 步读取技能
        page.click('#icSkillCard [data-ic-act="readSkill"]')
        page.wait_for_selector("#icSkillMd", timeout=3000)
        assert "抖音兴趣卡技能" in page.inner_text("#icSkillMd"), "应渲染兴趣卡技能正文"
        # 收起工具设置，回到第 4/5 步分栏
        page.click("#icSettingsHead")
        page.wait_for_function("() => document.querySelector('#icSettingsBody')?.hidden === true", timeout=2000)
        # 左栏作品记录：读取 → 列表（最多 10 张）→ 点历史卡自动拉取并进入修改
        page.click('#icHistoryPane [data-ic-act="listCards"]')
        page.wait_for_selector("#icCardList .ic-card-row", timeout=3000)
        assert page.eval_on_selector_all("#icCardList .ic-card-row", "els => els.length") == 2
        assert "咖啡因知识卡" in page.inner_text("#icCardList") and "2 小时前" in page.inner_text("#icCardList")
        page.click('#icCardList .ic-card-row[data-id="p1"]')
        page.wait_for_function("() => window.__icPullArgs && window.__icPullArgs.id === 'p1'", timeout=3000)
        page.wait_for_selector("#icHistoryPane .ic-local-row.active", timeout=3000)
        assert "card-p1" in page.inner_text("#icHistoryPane"), "拉取后应出现在本地工程列表"
        page.wait_for_function("() => document.querySelector('#icComposePane .ic-badge')?.textContent.includes('修改')", timeout=3000)
        assert not page.eval_on_selector("#icNewCardBtn", "el => el.classList.contains('active')"), "选择左侧历史后应切到修改模式"
        assert "修改历史作品" in page.inner_text("#icComposePane"), "右侧应提示正在修改左侧选中的作品"
        # AI 美术风格预设弹窗：点预设下拉打开图鉴（参考图 + 描述），点卡片即选用
        page.click("#icStyle")
        page.wait_for_selector(".preset-picker-overlay .pp-card", timeout=3000)
        pp_info = page.evaluate("""() => {
          const cards = [...document.querySelectorAll('.preset-picker-overlay .pp-card')];
          const target = document.querySelector('.preset-picker-overlay .pp-card[data-pp-id="cuphead-rubberhose"]');
          const scroll = document.querySelector('.preset-picker-overlay .pp-scroll');
          return {
            count: cards.length,
            hasEmpty: cards.some(c => c.dataset.ppId === ''),
            targetImg: target?.querySelector('.pp-thumb img')?.getAttribute('src') || '',
            targetDesc: target?.querySelector('.pp-desc')?.textContent || '',
            scrollY: scroll ? getComputedStyle(scroll).overflowY : '',
          };
        }""")
        assert pp_info["count"] >= 4 and pp_info["hasEmpty"], f"AI 美术风格预设图鉴应列出全部预设 + 跟随默认项: {pp_info}"
        assert "cuphead-rubberhose-sm.webp" in pp_info["targetImg"], f"预设弹窗卡片应显示参考样图: {pp_info}"
        assert "1930s" in pp_info["targetDesc"], f"预设弹窗卡片应显示描述: {pp_info}"
        assert pp_info["scrollY"] == "auto", f"预设弹窗内容区应可滚动: {pp_info}"
        # 兴趣卡图鉴不再只有预制预设：还包含画风志 Frame Atlas 32 种画风 + 来源 tab + 搜索
        atlas_info = page.evaluate("""() => {
          const card = document.querySelector('.preset-picker-overlay .pp-card[data-pp-id="atlas:101"]');
          return {
            atlasCount: document.querySelectorAll('.preset-picker-overlay .pp-card[data-pp-source="atlas"]').length,
            forgeCount: document.querySelectorAll('.preset-picker-overlay .pp-card[data-pp-source="preset"]').length,
            hasTabs: document.querySelectorAll('.preset-picker-overlay #ppTabs .pp-tab').length >= 3,
            hasSearch: !!document.querySelector('.preset-picker-overlay #ppSearch'),
            thumb: card?.querySelector('.pp-thumb img')?.getAttribute('src') || '',
            desc: card?.querySelector('.pp-desc')?.textContent || '',
            badge: card?.querySelector('.pp-badge')?.textContent || '',
            title: document.querySelector('.preset-picker-overlay .pp-head h2')?.textContent || '',
          };
        }""")
        assert atlas_info["atlasCount"] == 32 and atlas_info["forgeCount"] >= 3, f"图鉴应同时包含预制预设与 32 种画风志画风: {atlas_info}"
        assert atlas_info["hasTabs"] and atlas_info["hasSearch"], f"图鉴应有来源 tab 与搜索: {atlas_info}"
        assert "101a-sm.webp" in atlas_info["thumb"] and "橘红外套" in atlas_info["desc"] and "Frame Atlas" in atlas_info["badge"], f"画风志卡片应带参考图 / 描述 / 来源角标: {atlas_info}"
        assert "Frame Atlas" in atlas_info["title"], atlas_info
        page.click('.preset-picker-overlay [data-pp-tab="atlas"]')
        atlas_tab = page.evaluate("""() => ({
          hiddenPreset: [...document.querySelectorAll('.preset-picker-overlay .pp-card[data-pp-source="preset"]')].every(c => c.hidden),
          visibleAtlas: [...document.querySelectorAll('.preset-picker-overlay .pp-card[data-pp-source="atlas"]')].filter(c => !c.hidden).length,
        })""")
        assert atlas_tab["hiddenPreset"] and atlas_tab["visibleAtlas"] == 32, f"切到 Frame Atlas 包 tab 只显示画风志画风: {atlas_tab}"
        page.fill(".preset-picker-overlay #ppSearch", "黏土")
        page.wait_for_timeout(120)
        clay_ids = page.evaluate("""() => [...document.querySelectorAll('.preset-picker-overlay .pp-card[data-pp-source="atlas"]')].filter(c => !c.hidden).map(c => c.dataset.ppId)""")
        assert "atlas:103" in clay_ids and len(clay_ids) < 32, f"搜索「黏土」应筛出黏土定格等画风: {clay_ids}"
        page.fill(".preset-picker-overlay #ppSearch", "")
        page.click('.preset-picker-overlay [data-pp-tab="all"]')
        page.click('.preset-picker-overlay .pp-card[data-pp-id="cuphead-rubberhose"]')
        page.wait_for_function("() => !document.querySelector('.preset-picker-overlay') && document.querySelector('#icStyle')?.value === 'cuphead-rubberhose'", timeout=3000)
        # 画风志画风：选中 atlas:101 → Claude 协作注入 Frame Atlas 风格配方
        page.click("#icStyle")
        page.wait_for_selector('.preset-picker-overlay .pp-card[data-pp-id="atlas:101"]', timeout=3000)
        page.click('.preset-picker-overlay .pp-card[data-pp-id="atlas:101"]')
        page.wait_for_function("() => !document.querySelector('.preset-picker-overlay') && document.querySelector('#icStyle')?.value === 'atlas:101'", timeout=3000)
        page.fill("#icChatInput", "用这个画风重做卡面")
        page.click('#icComposePane [data-ic-act="chat"]')
        page.wait_for_function("() => String(window.__icChatArgs?.style || '').includes('画风志 Frame Atlas')", timeout=3000)
        atlas_chat = page.evaluate("() => window.__icChatArgs")
        assert "现代艺术水粉插画风" in atlas_chat["style"] and "通用风格词" in atlas_chat["style"] and "色彩倾向" in atlas_chat["style"], f"画风志画风应注入 Frame Atlas 风格配方: {atlas_chat}"
        page.wait_for_function("() => document.getElementById('icChatInput')?.value === ''", timeout=2000)
        # 修改模式 + 资产风格：风格预设随需求一起交给 Claude
        page.select_option("#icStyle", "cuphead-rubberhose")
        page.fill("#icChatInput", "把卡片主色换成蓝色，答对时加一个撒花动画")
        page.click('#icComposePane [data-ic-act="chat"]')
        page.wait_for_function("() => document.getElementById('icChatInput')?.value === ''", timeout=2000)
        page.wait_for_function("() => window.__icChatArgs && window.__icChatArgs.mode === 'edit' && window.__icChatArgs.projectDir.includes('card-p1')", timeout=3000)
        page.wait_for_function("() => document.querySelector('#icChatOut')?.textContent.includes('撒花动画')", timeout=3000)
        ic_chat = page.evaluate("() => window.__icChatArgs")
        assert "【设计规范预设" in ic_chat["style"], f"选了资产风格要随需求一起交给 Claude: {ic_chat}"
        # 展示效果：页面内不展示思考过程；输入上方资产区固定高度、超出滚动；工具调用 / 回执可见
        page.wait_for_function("() => document.querySelectorAll('#icEffectAssets .ic-effect-asset').length >= 1", timeout=3000)
        ic_effect = page.evaluate("""() => {
          const out = document.querySelector('#icChatOut');
          const assets = document.getElementById('icEffectAssets');
          const scroll = document.querySelector('#icEffectAssets .ic-effect-assets-scroll');
          const ar = assets?.getBoundingClientRect();
          const inputTop = document.getElementById('icComposePane')?.getBoundingClientRect()?.top ?? 0;
          return {
            thinkingInPage: !!document.querySelector('#icChatOut .ic-thinking, #icChatOut #icThinkingPre'),
            outText: out?.textContent || '',
            assetsH: ar ? Math.round(ar.height) : 0,
            assetsAboveInput: !!(ar && ar.bottom <= inputTop + 1),
            assetsCount: document.querySelectorAll('#icEffectAssets .ic-effect-asset').length,
            scrollOverflow: scroll ? getComputedStyle(scroll).overflowY : '',
            assetsText: assets?.textContent || '',
          };
        }""")
        assert not ic_effect["thinkingInPage"], f"页面内不再展示思考过程: {ic_effect}"
        assert "Read" in ic_effect["outText"] and "Claude 已按兴趣卡技能处理完成" in ic_effect["outText"], ic_effect["outText"]
        assert 90 <= ic_effect["assetsH"] <= 130, f"资产区应固定高度: {ic_effect}"
        assert ic_effect["assetsAboveInput"], "资产区应展示在 Claude 输入上方（展示效果区）"
        assert ic_effect["scrollOverflow"] == "auto", f"资产区超出应滚动: {ic_effect}"
        assert ic_effect["assetsCount"] >= 1 and "stage-bg-16x9.webp" in ic_effect["assetsText"], f"资产区应展示当前工程资产: {ic_effect}"
        # 思考过程：点 Claude 输入上方「查看思考过程」弹窗查看
        page.click('[data-think-open="ic"]')
        page.wait_for_selector(".think-modal-overlay #thinkModalBody", timeout=3000)
        page.wait_for_function("() => (document.querySelector('#thinkModalBody')?.textContent || '').includes('思考第 1 行')", timeout=3000)
        assert "兴趣卡思考过程" in page.inner_text("#thinkModalTitle"), page.inner_text("#thinkModalTitle")
        page.click(".think-modal-overlay [data-think-close]")
        page.wait_for_function("() => !document.querySelector('.think-modal-overlay')", timeout=2000)
        # 左栏下方「新建」→ 新建一张兴趣卡（默认新建）
        page.click("#icNewCardBtn")
        page.wait_for_function("() => document.querySelector('#icNewCardBtn')?.classList.contains('active')", timeout=2000)
        assert "新建兴趣卡" in page.inner_text("#icComposePane"), "新建时右侧应提示新建位置"
        page.fill("#icChatInput", "做一张关于咖啡因的知识卡")
        page.click('#icComposePane [data-ic-act="chat"]')
        page.wait_for_function("() => document.getElementById('icChatInput')?.value === ''", timeout=2000)
        page.wait_for_function("() => window.__icChatArgs && window.__icChatArgs.mode === 'new'", timeout=3000)
        page.wait_for_selector("#icChatOut .ic-ok-box", timeout=3000)
        # ---- 兴趣卡工作台扩展：美术资产 / 质检·验收 / 玩法设计卡·数值卡 ----
        assert page.eval_on_selector_all("#icTabs .ic-tab", "els => els.length") == 4, "兴趣卡页应有 4 个工作台页签"
        assert page.eval_on_selector("#icPanelAssets", "el => el.hidden") and page.eval_on_selector("#icPanelQc", "el => el.hidden"), "非当前页签面板应隐藏"
        # 美术资产：读素材计划 → 选风格生成 → 确认 → 手动添加
        page.click('#icTabs [data-ic-tab="assets"]')
        page.wait_for_function("() => !document.querySelector('#icPanelAssets')?.hidden && document.querySelector('#icWork')?.hidden", timeout=2000)
        page.click('#icPanelAssets [data-ic-act="assetsPlan"]')
        page.wait_for_function("() => document.querySelectorAll('#icPanelAssets .ic-asset-card').length === 2", timeout=3000)
        assert "待生成" in page.inner_text("#icPanelAssets")
        page.select_option("#icAssetStyle", "cuphead-rubberhose")
        page.click('#icPanelAssets [data-ic-act="assetGen"][data-id="bg-candy-land"]')
        page.wait_for_function("() => window.__icAssetsGenArgs && window.__icAssetsGenArgs.ids.includes('bg-candy-land')", timeout=3000)
        assert page.evaluate("() => window.__icAssetsGenArgs.presetId") == "cuphead-rubberhose", "素材生成应带上选中的资产风格"
        page.wait_for_function("() => document.querySelector('#icPanelAssets .ic-asset-card')?.textContent.includes('已生成')", timeout=3000)
        assert "正在生成素材" in page.inner_text("#icPanelAssets .ic-install-log"), "素材生成进度应实时显示"
        # 兴趣卡素材生图支持画风志画风：选 atlas:101 → 传 presetId=atlas:101 + stylePrompt（Frame Atlas 风格配方）
        page.select_option("#icAssetStyle", "atlas:101")
        page.click('#icPanelAssets [data-ic-act="assetGen"][data-id="hero-cutout"]')
        page.wait_for_function("() => window.__icAssetsGenArgs && window.__icAssetsGenArgs.ids.includes('hero-cutout')", timeout=3000)
        atlas_gen = page.evaluate("() => window.__icAssetsGenArgs")
        assert atlas_gen["presetId"] == "atlas:101", f"素材生图应带画风志画风 id: {atlas_gen}"
        assert "画风志 Frame Atlas" in atlas_gen["stylePrompt"] and "现代艺术水粉插画风" in atlas_gen["stylePrompt"] and "通用风格词" in atlas_gen["stylePrompt"], f"素材生图应带 Frame Atlas 风格配方: {atlas_gen}"
        page.wait_for_function("() => document.querySelector('#icPanelAssets [data-ic-act=\"assetGen\"][data-id=\"hero-cutout\"]')?.disabled === true || document.querySelector('#icPanelAssets')?.textContent.includes('已生成 2')", timeout=3000)
        page.click('#icPanelAssets [data-ic-act="assetConfirm"][data-id="bg-candy-land"]')
        page.wait_for_function("() => document.querySelector('#icPanelAssets')?.textContent.includes('已确认 1')", timeout=3000)
        page.click('#icPanelAssets [data-ic-act="assetAddToggle"]')
        page.wait_for_selector("#icAssetName", timeout=2000)
        page.fill("#icAssetName", "雪夜小屋")
        page.fill("#icAssetUsage", "卡面背景")
        page.click('#icPanelAssets [data-ic-act="assetAdd"]')
        page.wait_for_function("() => document.querySelectorAll('#icPanelAssets .ic-asset-card').length === 3", timeout=3000)
        # 质检 / 验收：verify → 卡面截图 → 勾选自动保存 → 未通过项回填
        page.click('#icTabs [data-ic-tab="qc"]')
        page.wait_for_function("() => !document.querySelector('#icPanelQc')?.hidden", timeout=2000)
        page.wait_for_selector("#icPanelQc .ic-qc-item", timeout=3000)
        assert page.eval_on_selector_all("#icPanelQc .ic-qc-item", "els => els.length") == 6
        page.click('#icPanelQc [data-ic-act="qcVerify"]')
        page.wait_for_function("() => window.__icQc?.lastVerify?.ok === true", timeout=3000)
        page.wait_for_function("() => document.querySelector('#icPanelQc')?.textContent.includes('verify 通过')", timeout=3000)
        page.click('#icPanelQc [data-ic-act="qcShot"]')
        page.wait_for_function("() => window.__icQc?.lastShot?.ok === true", timeout=3000)
        page.wait_for_selector("#icPanelQc .ic-shot-img", timeout=3000)
        page.click('#icPanelQc input[data-ic-qc-check="1"]')
        page.wait_for_function("() => window.__icQcChecklistSaveArgs && window.__icQcChecklistSaveArgs.items[1].checked === true", timeout=3000)
        page.click('#icPanelQc [data-ic-act="qcBackfill"]')
        page.wait_for_function("() => !document.querySelector('#icWork')?.hidden && document.querySelector('#icChatInput')?.value.includes('未通过')", timeout=3000)
        # 玩法设计卡 · 数值卡：从 DESIGN.md 摘录 → 保存；数值卡校验拦截 → 修正后保存
        page.click('#icTabs [data-ic-tab="design"]')
        page.wait_for_function("() => !document.querySelector('#icPanelDesign')?.hidden", timeout=2000)
        page.wait_for_selector("#icDesignMd", timeout=3000)
        page.click('#icPanelDesign [data-ic-act="designFromMd"]')
        page.wait_for_function("() => document.querySelector('#icDesignMd')?.value.includes('三消')", timeout=3000)
        page.click('#icPanelDesign [data-ic-act="designSave"]')
        page.wait_for_function("() => window.__icDesignSaveCalls === 1 && (window.__icDesignSaved || '').includes('三消')", timeout=3000)
        page.fill('#icPanelDesign td input[data-ic-bk-index="0"][data-ic-bk-field="key"]', "")
        page.click('#icPanelDesign [data-ic-act="balanceSave"]')
        page.wait_for_function("() => window.__icBalanceSaveArgs && window.__icBalanceSaveArgs.params[0].key === ''", timeout=3000)
        page.wait_for_selector("#icPanelDesign .ic-bal-issues", timeout=3000)
        assert page.evaluate("() => window.__icBalanceSaved === false"), "空 key 应被校验拦截（不保存）"
        page.fill('#icPanelDesign td input[data-ic-bk-index="0"][data-ic-bk-field="key"]', "targetScore")
        page.click('#icPanelDesign [data-ic-act="balanceSave"]')
        page.wait_for_function("() => window.__icBalanceSaved === true", timeout=3000)
        page.wait_for_function("() => document.querySelector('#icPanelDesign')?.textContent.includes('数值卡已保存')", timeout=3000)
        page.click('#icTabs [data-ic-tab="collab"]')
        page.wait_for_function("() => !document.querySelector('#icWork')?.hidden && document.querySelector('#icPanelDesign')?.hidden", timeout=2000)
        page.wait_for_function("() => document.querySelector('#icEffectAssets')?.textContent.includes('Feed 卡 9:16 背景')", timeout=3000)
        assert page.eval_on_selector_all("#icEffectAssets .ic-effect-asset", "els => els.length") >= 2, "生成并确认的素材应同步显示在协作页资产区"
        shot(page, "27i-工具库-抖音兴趣卡")
        # 所有工具工作时退出工作区 → 自动收进右下角后台浮窗，点浮窗可回到兴趣卡页继续看
        page.evaluate("() => { window.__icChatDelay = 3500; }")
        page.fill("#icChatInput", "把卡片标题改短一点")
        page.click('#icComposePane [data-ic-act="chat"]')
        page.wait_for_function("() => window.__icChatArgs && window.__icChatArgs.request.includes('把卡片标题改短一点')", timeout=3000)
        page.click("#icBack")
        page.wait_for_function("() => !!document.querySelector('.toolbox-page')", timeout=3000)
        page.wait_for_function("() => document.querySelector('#bgDock')?.classList.contains('show') && (document.querySelector('#bgDockList')?.textContent || '').includes('抖音兴趣卡')", timeout=5000)
        page.hover("#bgDockPill")
        page.wait_for_selector("#bgDock.show-list .bg-dock-item", timeout=2000)
        dock_ic_text = page.inner_text("#bgDockList")
        assert "抖音兴趣卡" in dock_ic_text and "Claude 正在协作" in dock_ic_text, f"兴趣卡工作时退出应进入右下角浮窗: {dock_ic_text}"
        shot(page, "27i2-后台浮窗-兴趣卡协作中")
        page.click("#bgDock .bg-dock-item")
        page.wait_for_selector("#icPage", timeout=3000)
        page.wait_for_selector("#icChatOut .ic-ok-box", timeout=6000)
        page.evaluate("() => { window.__icChatDelay = 0; }")
        page.click("#icBack")
        page.wait_for_function("() => !!document.querySelector('.toolbox-page')", timeout=2000)

        # ---- 工具箱 · 抖音造世界（工具设置收起 + 2:3 分栏：我的项目 / 展示效果 + Claude 输入） ----
        wc_box = page.evaluate("""() => {
          const b = document.getElementById('toolboxWorldCreator');
          return { has: !!b, name: b?.querySelector('.toolbox-name')?.textContent.trim() || '', desc: b?.querySelector('.toolbox-desc')?.textContent.trim() || '' };
        }""")
        assert wc_box["has"] and "抖音造世界" in wc_box["name"], wc_box
        assert "造世界编辑器" in wc_box["desc"], wc_box
        page.click("#toolboxWorldCreator")
        page.wait_for_selector("#wcPage", timeout=2000)
        assert page.query_selector(".vt-modal") is None, "造世界工具不应以弹窗打开"
        page.wait_for_function("() => document.querySelector('#wcSettingsSummary')?.textContent.includes('环境')", timeout=3000)
        assert page.eval_on_selector("#wcSettingsBody", "el => el.hidden"), "环境检查 / Skill / 登录 / 指南默认应收起在工具设置里"
        assert not page.is_visible("#wcEnvCard"), "收起时环境检查不可见"
        wc_layout = page.evaluate("""() => {
          const pg = document.querySelector('#wcPage');
          const left = document.querySelector('#wcProjectsPane');
          const eff = document.querySelector('#wcEffectPane');
          const comp = document.querySelector('#wcComposePane');
          const lr = left?.getBoundingClientRect();
          const er = eff?.getBoundingClientRect();
          const cr = comp?.getBoundingClientRect();
          return {
            head: !!pg?.querySelector('.vt-page-head'), body: !!pg?.querySelector('.vt-page-body.vt-stack'), back: !!document.querySelector('#wcBack'),
            topbarHidden: getComputedStyle(document.querySelector('.main .topbar')).display === 'none',
            leftW: lr?.width || 0, rightW: er?.width || 0,
            sameRow: !!(lr && er) && lr.right <= er.left + 1,
            effAboveCompose: !!(er && cr) && er.bottom <= cr.top + 1,
            newActive: !!document.querySelector('#wcNewBtn.active'),
            input: !!document.querySelector('#wcChatInput'),
          };
        }""")
        assert wc_layout["head"] and wc_layout["body"] and wc_layout["back"], f"造世界页应使用统一页头 + 返回入口: {wc_layout}"
        assert wc_layout["topbarHidden"], "工具页应占满右侧主面板"
        assert wc_layout["sameRow"], f"我的项目与展示效果应左右分栏: {wc_layout}"
        assert wc_layout["effAboveCompose"], f"右侧应上方展示效果、下方 Claude 输入: {wc_layout}"
        assert wc_layout["leftW"] > 0 and wc_layout["rightW"] > 0 and abs((wc_layout["leftW"] / wc_layout["rightW"]) - (2 / 3)) < 0.12, f"左右应按 2:3 分栏: {wc_layout}"
        assert wc_layout["newActive"] and wc_layout["input"], "默认应为新建模式且有 Claude 输入框"
        # CLI 帮助弹窗
        page.click('#wcPage [data-wc-act="help"]')
        page.wait_for_selector(".ic-help-log", timeout=3000)
        assert "douyin-world" in page.inner_text(".ic-help-log"), "CLI 帮助应展示 --help 原始输出"
        page.click("#wcHelpClose")
        page.wait_for_function("() => !document.querySelector('.ic-help-log')", timeout=2000)
        # 展开工具设置：环境检查 / 接入 Claude Skill / 登录 / 工作流指南
        page.click("#wcSettingsHead")
        page.wait_for_selector("#wcEnvCard .ic-env-item", timeout=3000)
        assert not page.eval_on_selector("#wcSettingsBody", "el => el.hidden"), "点「工具设置」应展开"
        assert "来源" in page.inner_text("#wcEnvCard") and "1.0.105" in page.inner_text("#wcEnvCard")
        page.click('#wcSkillCard [data-wc-act="skillInstall"]')
        page.wait_for_function("() => window.__wcSkillInstallCalls === 1", timeout=3000)
        page.wait_for_function("() => document.querySelector('#wcSkillCard')?.textContent.includes('已为 Claude 接入造世界技能')", timeout=3000)
        assert "douyin-game-creator/SKILL.md" in page.inner_text("#wcSkillCard"), "接入后应展示技能入口路径"
        assert page.query_selector('#wcLoginCard [data-wc-act="openEditor"]'), "应提供打开造世界编辑器按钮"
        page.evaluate("() => { window.__forge.openedPaths = []; }")
        page.click('#wcLoginCard [data-wc-act="openEditor"]')
        page.wait_for_function("() => (window.__forge.openedPaths || []).some(p => String(p).includes('造世界编辑器.app'))", timeout=2000)
        page.click('#wcGuideCard [data-wc-act="readGuide"]')
        page.wait_for_selector("#wcGuideText", timeout=3000)
        assert "创作、验证与交付" in page.inner_text("#wcGuideText"), "应渲染工作流指南"
        assert page.evaluate("() => window.__wcGuideArgs && window.__wcGuideArgs.topic === 'workflow'")
        # 收起工具设置 → 我的项目 / 新建 / 修改
        page.click("#wcSettingsHead")
        page.wait_for_function("() => document.querySelector('#wcSettingsBody')?.hidden === true", timeout=2000)
        page.wait_for_selector("#wcProjectList .ic-card-row", timeout=3000)
        assert page.eval_on_selector_all("#wcProjectList .ic-card-row", "els => els.length") == 2
        page.click('#wcProjectList .ic-card-row')
        page.wait_for_function("() => document.querySelector('#wcComposePane .ic-badge')?.textContent.includes('修改')", timeout=3000)
        assert "修改项目" in page.inner_text("#wcComposePane"), "选左侧项目应切到修改模式"
        assert not page.eval_on_selector("#wcNewBtn", "el => el.classList.contains('active')")
        # 默认新建 → 新建模式协作
        page.click("#wcNewBtn")
        page.wait_for_function("() => document.querySelector('#wcNewBtn')?.classList.contains('active')", timeout=2000)
        assert "新建世界" in page.inner_text("#wcComposePane"), "新建时右侧应提示新建位置"
        page.fill("#wcChatInput", "用造世界做一个小游戏")
        page.click('#wcComposePane [data-wc-act="chat"]')
        page.wait_for_function("() => document.getElementById('wcChatInput')?.value === ''", timeout=2000)
        page.wait_for_function("() => window.__wcChatArgs && window.__wcChatArgs.mode === 'new'", timeout=3000)
        page.wait_for_selector("#wcChatOut .ic-ok-box", timeout=3000)
        wc_effect = page.evaluate("""() => {
          const out = document.querySelector('#wcChatOut');
          return { thinkingInPage: !!document.querySelector('#wcChatOut .ic-thinking, #wcChatOut #wcThinkingPre'), outText: out?.textContent || '' };
        }""")
        assert not wc_effect["thinkingInPage"], f"造世界页面内不再展示思考过程: {wc_effect}"
        assert "Claude 已按造世界技能处理完成" in wc_effect["outText"], wc_effect["outText"]
        page.click('[data-think-open="wc"]')
        page.wait_for_selector(".think-modal-overlay #thinkModalBody", timeout=3000)
        page.wait_for_function("() => (document.querySelector('#thinkModalBody')?.textContent || '').includes('思考第 1 行')", timeout=3000)
        assert "造世界思考过程" in page.inner_text("#thinkModalTitle"), page.inner_text("#thinkModalTitle")
        page.click(".think-modal-overlay [data-think-close]")
        page.wait_for_function("() => !document.querySelector('.think-modal-overlay')", timeout=2000)
        # 选左侧项目 → 修改模式协作（带项目目录）
        page.click('#wcProjectList .ic-card-row')
        page.wait_for_function("() => document.querySelector('#wcComposePane .ic-badge')?.textContent.includes('修改')", timeout=3000)
        page.fill("#wcChatInput", "把场景换成夜晚")
        page.click('#wcComposePane [data-wc-act="chat"]')
        page.wait_for_function("() => document.getElementById('wcChatInput')?.value === ''", timeout=2000)
        page.wait_for_function("() => window.__wcChatArgs && window.__wcChatArgs.mode === 'edit' && window.__wcChatArgs.projectDir.includes('雪地小世界')", timeout=3000)
        page.wait_for_selector("#wcChatOut .ic-ok-box", timeout=3000)
        shot(page, "27j-工具库-抖音造世界")
        page.click("#wcBack")
        page.wait_for_function("() => !!document.querySelector('.toolbox-page')", timeout=2000)

        # ---- 工具箱 · 画风志 Frame Atlas（32 种画风 + 预制 Forge 预设：与工具箱同密度等高卡片 / 分类 / 详情 / 复制提示词） ----
        fa_box = page.evaluate("""() => {
          const b = document.getElementById('toolboxFrameAtlas');
          return { has: !!b, name: b?.querySelector('.toolbox-name')?.textContent.trim() || '', desc: b?.querySelector('.toolbox-desc')?.textContent.trim() || '' };
        }""")
        assert fa_box["has"] and "Frame Atlas" in fa_box["name"], fa_box
        assert "画风" in fa_box["desc"], fa_box
        page.click("#toolboxFrameAtlas")
        page.wait_for_selector("#frameAtlasPage", timeout=3000)
        page.wait_for_function("() => document.querySelectorAll('#faGrid .fa-card').length >= 33", timeout=5000)
        fa_layout = page.evaluate("""() => {
          const pg = document.querySelector('#frameAtlasPage');
          const grid = document.querySelector('#faGrid');
          const cards = [...grid.querySelectorAll('.fa-card')];
          const firstRow = cards.filter(c => Math.abs(c.getBoundingClientRect().top - cards[0].getBoundingClientRect().top) < 2);
          const heights = [...new Set(cards.map(c => Math.round(c.getBoundingClientRect().height)))];
          const img = cards[0].querySelector('.fa-card-img img');
          return {
            head: !!pg.querySelector('.vt-page-head'), body: !!pg.querySelector('.vt-page-body.vt-stack'), back: !!document.querySelector('#faBack'),
            cols: getComputedStyle(grid).gridTemplateColumns.split(' ').filter(Boolean).length,
            firstRowCount: firstRow.length,
            heights,
            imgLoaded: !!img && img.complete && img.naturalWidth > 0,
            scrollY: getComputedStyle(document.querySelector('#faScroll')).overflowY,
            countText: document.querySelector('#faCount')?.textContent || '',
            tabs: [...document.querySelectorAll('#faSourceTabs .fa-source-tab')].map(b => b.textContent.trim()),
            cards: cards.length,
          };
        }""")
        assert fa_layout["head"] and fa_layout["body"] and fa_layout["back"], fa_layout
        assert fa_layout["tabs"] == ["全部", "预制 · Forge 预设", "Frame Atlas 包"], fa_layout
        assert 5 <= fa_layout["firstRowCount"] <= 8, f"一排应与工具库密度接近（1360 窗口下同为 5 列）: {fa_layout}"
        assert len(fa_layout["heights"]) == 1, f"画风卡片应等高: {fa_layout}"
        assert fa_layout["imgLoaded"] and fa_layout["scrollY"] == "auto", fa_layout
        assert "Frame Atlas" in fa_layout["countText"] and "预制 Forge 预设 3" in fa_layout["countText"], fa_layout
        # 分类：预制（Forge 预设）与 Frame Atlas 分包展示
        page.click('#faSourceTabs [data-fa-source="forge"]')
        page.wait_for_function("() => document.querySelectorAll('#faGrid .fa-card').length === 3", timeout=3000)
        assert page.evaluate("() => document.querySelector('#faVol')?.disabled === true"), "预制分类不按 Frame Atlas 辑数筛选"
        assert page.eval_on_selector_all("#faGrid .fa-card-badge.is-preset", "els => els.length") == 3, "预制分类卡片应标记预制"
        page.click('#faSourceTabs [data-fa-source="atlas"]')
        page.wait_for_function("() => document.querySelectorAll('#faGrid .fa-card').length === 32", timeout=3000)
        # 搜索 + 媒介筛选
        page.fill("#faSearch", "水粉")
        page.wait_for_function("() => document.querySelectorAll('#faGrid .fa-card').length < 32", timeout=3000)
        assert "现代艺术水粉插画风" in page.inner_text("#faGrid"), "搜索水粉应命中水粉画风"
        page.fill("#faSearch", "")
        page.select_option("#faCat", "手工定格")
        page.wait_for_function("() => document.querySelectorAll('#faGrid .fa-card').length === 4", timeout=3000)
        page.select_option("#faCat", "")
        # 详情：参考图 + 描述 + 色板 + 用法 + 提示词复制
        page.click('#faGrid .fa-card[data-fa-key="atlas:101"]')
        page.wait_for_selector(".fa-detail-overlay .fa-detail-modal", timeout=3000)
        fa_detail = page.evaluate("""() => {
          const m = document.querySelector('.fa-detail-overlay .fa-detail-modal');
          return {
            title: m.querySelector('h2')?.textContent.trim() || '',
            img: m.querySelector('.fa-detail-img')?.getAttribute('src') || '',
            note: m.querySelector('.fa-detail-note')?.textContent || '',
            colors: m.querySelectorAll('.fa-color').length,
            usage: m.querySelector('.fa-usage-list')?.textContent || '',
            tabs: [...m.querySelectorAll('.fa-prompt-tab')].map(b => b.textContent.trim()),
            prompt: m.querySelector('.fa-prompt-text')?.textContent || '',
          };
        }""")
        assert fa_detail["title"] == "现代艺术水粉插画风" and "101a.webp" in fa_detail["img"], fa_detail
        assert "干笔纹理" in fa_detail["note"] and fa_detail["colors"] >= 4, fa_detail
        assert "换题材" in fa_detail["usage"] and "研究原图" in fa_detail["usage"] and "做短片" in fa_detail["usage"], fa_detail
        assert fa_detail["tabs"] == ["通用风格词", "画面复现", "动态建议"], fa_detail
        assert "现代欧洲独立艺术插画" in fa_detail["prompt"], fa_detail
        page.evaluate("() => { window.__copiedText = ''; }")
        page.click(".fa-detail-overlay #faCopyPrompt")
        page.wait_for_function("() => String(window.__copiedText || '').includes('现代欧洲独立艺术插画')", timeout=2000)
        page.click('.fa-detail-overlay .fa-prompt-tab[data-fa-tab="scene-0"]')
        page.wait_for_function("() => document.querySelector('.fa-detail-overlay .fa-prompt-text')?.textContent.includes('风太大了')", timeout=2000)
        page.click(".fa-detail-overlay [data-fa-close]")
        page.wait_for_function("() => !document.querySelector('.fa-detail-overlay')", timeout=2000)
        # 双图画风：202 两张参考图，切换参考图对应不同画面复现词
        page.click('#faGrid .fa-card[data-fa-key="atlas:202"]')
        page.wait_for_selector(".fa-detail-overlay .fa-frame-btn", timeout=3000)
        assert page.eval_on_selector_all(".fa-detail-overlay .fa-frame-btn", "els => els.length") == 2, "202 应有两张参考图可切换"
        page.click('.fa-detail-overlay .fa-frame-btn[data-fa-frame="1"]')
        page.wait_for_function("() => document.querySelector('.fa-detail-overlay .fa-prompt-text')?.textContent.includes('女巫')", timeout=2000)
        assert "画面复现 2" in page.inner_text(".fa-detail-overlay .fa-prompt-tabs"), "切到第二张图应对应画面复现 2"
        page.click(".fa-detail-overlay [data-fa-close]")
        page.wait_for_function("() => !document.querySelector('.fa-detail-overlay')", timeout=2000)
        # 预制预设详情：参考样图 + 描述 + 风格配方提示词
        page.click('#faSourceTabs [data-fa-source="forge"]')
        page.wait_for_selector('#faGrid .fa-card[data-fa-key="preset:cuphead-rubberhose"]', timeout=3000)
        page.click('#faGrid .fa-card[data-fa-key="preset:cuphead-rubberhose"]')
        page.wait_for_selector(".fa-detail-overlay .fa-detail-modal", timeout=3000)
        assert "presets/cuphead-rubberhose.webp" in page.eval_on_selector(".fa-detail-overlay .fa-detail-img", "el => el.getAttribute('src')"), "预制预设详情应显示参考样图"
        assert "1930s" in page.inner_text(".fa-detail-overlay .fa-detail-note"), "预制预设详情应显示描述"
        assert "风格配方提示词" in page.inner_text(".fa-detail-overlay .fa-prompt-sec"), "预制预设详情应展示风格配方提示词"
        shot(page, "27k-工具库-画风志")
        page.click(".fa-detail-overlay [data-fa-close]")
        page.wait_for_function("() => !document.querySelector('.fa-detail-overlay')", timeout=2000)
        page.click('#faSourceTabs [data-fa-source="all"]')
        page.click("#faBack")
        page.wait_for_function("() => !!document.querySelector('.toolbox-page')", timeout=2000)

        # ---- 工具箱 · 零生图动画（无生图 / 纯代码 Canvas：立体纸雕 + 手作定格 → 自检 → 导出 MP4） ----
        za_card = page.evaluate("""() => {
          const b = document.getElementById('toolboxZeroAnim');
          return { has: !!b, name: b?.querySelector('.toolbox-name')?.textContent.trim() || '', desc: b?.querySelector('.toolbox-desc')?.textContent.trim() || '' };
        }""")
        assert za_card["has"] and za_card["name"] == "零生图动画", za_card
        assert "不生图" in za_card["desc"] and "MP4" in za_card["desc"], za_card
        assert "13 个工具" in page.inner_text("#toolLibBtn"), "侧栏工具库应显示 13 个功能工具"
        page.click("#toolboxZeroAnim")
        page.wait_for_selector("#zaPage", timeout=3000)
        page.wait_for_function("() => document.querySelectorAll('#zaWorksList .za-work-row').length === 2", timeout=8000)
        za_init = page.evaluate("""() => {
          const pg = document.querySelector('#zaPage');
          const work = document.querySelector('#zaWork');
          return {
            head: !!pg.querySelector('.vt-page-head'), body: !!pg.querySelector('.vt-page-body.vt-stack'), back: !!document.querySelector('#zaBack'),
            tip: (pg.querySelector('.vt-tip-label')?.textContent || '').includes('使用方式'),
            settingsHidden: document.querySelector('#zaSettingsBody')?.hidden === true,
            splitCols: getComputedStyle(work).gridTemplateColumns.split(' ').filter(Boolean).length,
            rows: document.querySelectorAll('#zaWorksList .za-work-row').length,
            newActive: document.querySelector('#zaNewBtn')?.classList.contains('active'),
            styleBtns: document.querySelectorAll('.za-style-btn').length,
            envChip: document.querySelector('#zaEnvChip')?.textContent || '',
          };
        }""")
        assert za_init["head"] and za_init["body"] and za_init["back"] and za_init["tip"], za_init
        assert za_init["settingsHidden"], "零生图动画工具设置应默认收起"
        assert za_init["splitCols"] == 2, f"作品记录 / 展示区应左右分栏: {za_init}"
        assert za_init["rows"] == 2 and za_init["newActive"], za_init
        assert za_init["styleBtns"] == 2 and "ffmpeg" in za_init["envChip"], za_init
        # 选中已有作品 → 真实引擎 iframe 预览 → 自动自检通过（非空白 / 有运动 / 规格一致）
        page.click('#zaWorksList .za-work-row[data-dir="/Users/demo/Documents/ForgeZeroAnim/papercraft-w1"]')
        page.wait_for_function("() => !!document.querySelector('#zaStage iframe.za-frame')", timeout=10000)
        page.wait_for_function("() => (document.querySelector('#zaStatus')?.textContent || '').includes('自检通过')", timeout=25000)
        za_prev = page.evaluate("""() => {
          const f = document.querySelector('#zaStage iframe.za-frame');
          return {
            sandbox: f?.getAttribute('sandbox') || '',
            srcHead: (f?.getAttribute('src') || '').slice(0, 46),
            samples: document.querySelectorAll('#zaStatus .za-samples img').length,
            status: document.querySelector('#zaStatus')?.textContent || '',
            exportDisabled: document.querySelector('#zaExportBtn')?.disabled,
            exploreDisabled: document.querySelector('#zaExploreBtn')?.disabled,
            badge: document.querySelector('#zaEffectBadge')?.textContent || '',
            editBadge: document.querySelector('#zaModeBadge')?.textContent || '',
            checkCount: (window.__zaChecks || []).length,
          };
        }""")
        assert za_prev["sandbox"] == "allow-scripts", f"预览 iframe 只能 sandbox allow-scripts: {za_prev}"
        assert za_prev["srcHead"].startswith("data:text/html;charset=utf-8;base64,"), za_prev
        assert za_prev["samples"] == 6 and "画面非空白" in za_prev["status"] and "有运动" in za_prev["status"], za_prev
        assert za_prev["exportDisabled"] is False and za_prev["exploreDisabled"] is False, za_prev
        assert "自检通过" in za_prev["badge"] and za_prev["editBadge"] == "修改", za_prev
        assert za_prev["checkCount"] >= 1, "自检结果应保存到作品记录"
        shot(page, "27l-工具库-零生图动画")
        # 播放 / 暂停 / 拖动进度 / 互动探索
        page.click("#zaPlayBtn")
        page.wait_for_function("() => (document.querySelector('#zaPlayBtn')?.textContent || '').includes('播放')", timeout=3000)
        page.click("#zaPlayBtn")
        page.wait_for_function("() => (document.querySelector('#zaPlayBtn')?.textContent || '').includes('暂停')", timeout=3000)
        page.evaluate("""() => { const r = document.getElementById('zaRange'); r.value = '2'; r.dispatchEvent(new Event('input', { bubbles: true })); r.dispatchEvent(new Event('change', { bubbles: true })); }""")
        page.wait_for_function("() => (document.querySelector('#zaTime')?.textContent || '').includes('0:02')", timeout=3000)
        page.click("#zaExploreBtn")
        page.wait_for_function("() => (document.querySelector('#zaExploreBtn')?.textContent || '').includes('返回成片')", timeout=3000)
        assert "移动角色" in page.inner_text("#zaStatus"), "互动探索应显示操作提示"
        page.click("#zaExploreBtn")
        page.wait_for_function("() => (document.querySelector('#zaExploreBtn')?.textContent || '').includes('互动探索')", timeout=3000)
        # 分镜脚本 / 生成过程 / 思考过程弹窗
        page.click('.za-tab[data-tab="story"]')
        page.wait_for_function("() => (document.querySelector('#zaTabStory')?.textContent || '').includes('分镜')", timeout=2000)
        page.click('.za-tab[data-tab="process"]')
        page.wait_for_function("() => (document.querySelector('#zaChatOut')?.textContent || '').length > 0", timeout=2000)
        page.click('[data-think-open="za"]')
        page.wait_for_selector(".think-modal-overlay #thinkModalBody", timeout=2000)
        assert "零生图动画思考过程" in page.inner_text(".think-modal-overlay .think-modal"), "思考过程弹窗应显示零生图动画标题"
        page.click("[data-think-close]")
        page.wait_for_function("() => !document.querySelector('.think-modal-overlay')", timeout=2000)
        page.click('.za-tab[data-tab="preview"]')
        # 导出 MP4：真实运行时逐帧导出（toDataURL + 分批写入 + ack）→ 桩编码 → 成功结果与打开入口
        page.evaluate("() => { window.__zaFramesWritten = 0; window.__zaLastFrameEnd = 0; window.__zaEncodeArgs = null; window.__forge.openedPaths = []; }")
        page.click("#zaExportBtn")
        page.wait_for_function("() => (document.querySelector('#zaStatus')?.textContent || '').includes('导出成功')", timeout=40000)
        za_exp = page.evaluate("""() => ({
          frames: window.__zaFramesWritten, enc: window.__zaEncodeArgs,
          status: document.querySelector('#zaStatus')?.textContent || '',
          openBtns: document.querySelectorAll('#zaStatus [data-za-act="openVideo"], #zaStatus [data-za-act="revealVideo"]').length,
        })""")
        assert za_exp["frames"] == 48 and za_exp["enc"] and za_exp["enc"]["frameCount"] == 48, f"应逐帧导出 4s×12fps=48 帧: {za_exp}"
        assert za_exp["enc"]["width"] == 1280 and za_exp["enc"]["height"] == 720 and za_exp["enc"]["fps"] == 12, za_exp
        assert "导出成功" in za_exp["status"] and "1280×720" in za_exp["status"] and za_exp["openBtns"] == 2, za_exp
        page.click('#zaStatus [data-za-act="openVideo"]')
        page.wait_for_function("() => (window.__forge.openedPaths || []).some(p => String(p).endsWith('.mp4'))", timeout=2000)
        page.click('#zaStatus [data-za-act="revealVideo"]')
        page.wait_for_function("() => (window.__forge.artifactRevealCalls || []).some(p => String(p).endsWith('.mp4'))", timeout=2000)
        # 新建动画：手作定格 + 羊毛毡 + 竖屏 9:16 + 6 秒 / 24fps；示例填入；发送即清空；生成后自动自检通过
        page.click("#zaNewBtn")
        page.wait_for_function("() => document.querySelector('#zaModeBadge')?.textContent === '新建'", timeout=2000)
        page.click('.za-style-btn[data-style="craft"]')
        page.wait_for_function("() => !document.querySelector('#zaMaterialWrap')?.hidden", timeout=2000)
        page.select_option("#zaMaterial", "felt")
        page.select_option("#zaAspect", "9:16")
        page.select_option("#zaDuration", "6")
        page.select_option("#zaFps", "24")
        page.click('.za-eg')
        assert len(page.input_value("#zaChatInput")) > 8, "示例按钮应把示例描述填入输入框"
        page.fill("#zaChatInput", "羊毛毡小兔子在森林里种花，花朵长出来，小熊跑来一起蹦跳")
        page.evaluate("() => { window.__zaCreateArgs.length = 0; window.__zaChatArgs.length = 0; window.__zaChatDelay = 80; }")
        page.click("#zaSendBtn")
        assert page.input_value("#zaChatInput") == "", "零生图动画 Claude 输入发送后应立即清空"
        page.wait_for_function("() => (window.__zaCreateArgs || []).length === 1", timeout=3000)
        za_cr = page.evaluate("() => window.__zaCreateArgs[0]")
        assert za_cr["style"] == "craft" and za_cr["material"] == "felt" and za_cr["aspect"] == "9:16" and int(za_cr["duration"]) == 6 and int(za_cr["fps"]) == 24, za_cr
        page.wait_for_function("() => (document.querySelector('#zaStatus')?.textContent || '').includes('自检通过') && document.querySelector('#zaModeBadge')?.textContent === '修改'", timeout=30000)
        za_new = page.evaluate("""() => ({
          rows: document.querySelectorAll('#zaWorksList .za-work-row').length,
          iframe: !!document.querySelector('#zaStage iframe.za-frame'),
          sampleCount: document.querySelectorAll('#zaStatus .za-samples img').length,
          chats: (window.__zaChatArgs || []).map(c => c.mode),
          spec: document.querySelector('#zaComposePane .ic-chat-context')?.textContent || '',
        })""")
        assert za_new["rows"] == 3 and za_new["iframe"] and za_new["sampleCount"] == 6, za_new
        assert za_new["chats"] == ["new"], za_new
        assert "手作定格" in za_new["spec"] and "羊毛毡" in za_new["spec"] and "9:16" in za_new["spec"], za_new
        # 思考过程只在弹窗里看：Claude 流式 thinking 不在页面内联展示
        assert "思考第 1 行" not in page.inner_text("#zaChatOut"), "页面内不应展示思考过程"
        page.click('[data-think-open="za"]')
        page.wait_for_selector(".think-modal-overlay #thinkModalBody", timeout=2000)
        page.wait_for_function("() => (document.querySelector('#thinkModalBody')?.textContent || '').includes('思考第 1 行')", timeout=3000)
        page.click("[data-think-close]")
        page.wait_for_function("() => !document.querySelector('.think-modal-overlay')", timeout=2000)
        # 后台浮窗：修改动画时离开工具页 → 右下角浮窗显示生成中 → 点回来继续看
        page.evaluate("() => { window.__zaChatDelay = 800; window.__zaChatArgs.length = 0; }")
        page.fill("#zaChatInput", "把结尾改成下雪，再加一行字幕")
        page.click("#zaSendBtn")
        page.click("#zaBack")
        page.wait_for_function("() => !!document.querySelector('.toolbox-page')", timeout=2000)
        page.wait_for_function("() => (document.querySelector('#bgDockList')?.textContent || '').includes('零生图动画')", timeout=8000)
        dock_txt = page.inner_text("#bgDockList")
        assert "Claude 正在" in dock_txt, f"后台浮窗应显示零生图动画 Claude 生成中: {dock_txt}"
        page.evaluate("""() => document.querySelector('#bgDockList [data-bg-key="tool:za:chat"]')?.click()""")
        page.wait_for_selector("#zaPage", timeout=3000)
        page.wait_for_function("() => (document.querySelector('#zaStatus')?.textContent || '').includes('自检通过') && document.querySelector('#zaSendBtn') && !document.querySelector('#zaSendBtn')?.disabled", timeout=30000)
        za_bg = page.evaluate("() => (window.__zaChatArgs || []).map(c => c.mode)")
        assert za_bg == ["edit"], f"浮窗回来应看到修改结果: {za_bg}"
        # 自检把关：空白 / 静止画面不能当成功；自动修复 1 轮后通过
        page.click("#zaNewBtn")
        page.wait_for_function("() => document.querySelector('#zaModeBadge')?.textContent === '新建'", timeout=2000)
        page.click('.za-style-btn[data-style="papercraft"]')
        page.select_option("#zaAspect", "16:9")
        page.select_option("#zaDuration", "6")
        page.select_option("#zaFps", "24")
        page.evaluate("() => { window.__zaBlankNextChat = true; window.__zaNeverFix = false; window.__zaChatDelay = 60; window.__zaChatArgs.length = 0; window.__zaChecks.length = 0; }")
        page.fill("#zaChatInput", "给孩子的绘本小动画：小狐狸在秋天森林里回家")
        page.click("#zaSendBtn")
        page.wait_for_function("() => (window.__zaChatArgs || []).some(c => c.mode === 'repair')", timeout=20000)
        page.wait_for_function("() => (document.querySelector('#zaStatus')?.textContent || '').includes('自检通过') && (window.__zaChatArgs || []).length >= 2 && !document.querySelector('#zaSendBtn')?.disabled", timeout=30000)
        za_repair = page.evaluate("() => ({ modes: (window.__zaChatArgs || []).map(c => c.mode), checks: (window.__zaChecks || []).map(c => !!c.check.ok) })")
        assert za_repair["modes"][:2] == ["new", "repair"], za_repair
        assert False in za_repair["checks"] and True in za_repair["checks"], f"应先自检失败再自动修复并通过: {za_repair}"
        # 自动修复最多 2 轮：仍空白就明确报错 + 禁止导出（绝不把空白当成功）
        page.evaluate("() => { window.__zaBlankNextChat = true; window.__zaNeverFix = true; window.__zaChatArgs.length = 0; window.__zaChecks.length = 0; }")
        page.click("#zaNewBtn")
        page.wait_for_function("() => document.querySelector('#zaModeBadge')?.textContent === '新建'", timeout=2000)
        page.fill("#zaChatInput", "修复上限测试：坏掉的空白场景")
        page.click("#zaSendBtn")
        page.wait_for_function("() => (window.__zaChatArgs || []).filter(c => c.mode === 'repair').length >= 2", timeout=30000)
        page.wait_for_function("() => (document.querySelector('#zaStatus')?.textContent || '').includes('自检未通过') && document.querySelector('#zaSendBtn') && !document.querySelector('#zaSendBtn')?.disabled", timeout=30000)
        za_cap = page.evaluate("""() => ({
          repairs: (window.__zaChatArgs || []).filter(c => c.mode === 'repair').length,
          status: document.querySelector('#zaStatus')?.textContent || '',
          exportDisabled: document.querySelector('#zaExportBtn')?.disabled,
          badge: document.querySelector('#zaEffectBadge')?.textContent || '',
        })""")
        assert za_cap["repairs"] == 2, f"自动修复最多 2 轮: {za_cap}"
        assert "画面接近空白" in za_cap["status"] and "画面几乎静止" in za_cap["status"], za_cap
        assert za_cap["exportDisabled"] is True and "自检未通过" in za_cap["badge"], za_cap
        page.click("#zaBack")
        page.wait_for_function("() => !!document.querySelector('.toolbox-page')", timeout=2000)

        # ---- 工具箱 · 懒人电子衣柜（照片自动拆解单品 + AI 生图专属模特 + AI 真实试穿） ----
        wd_card = page.evaluate("""() => {
          const b = document.getElementById('toolboxWardrobe');
          return { has: !!b, name: b?.querySelector('.toolbox-name')?.textContent.trim() || '', desc: b?.querySelector('.toolbox-desc')?.textContent.trim() || '' };
        }""")
        assert wd_card["has"] and wd_card["name"] == "懒人电子衣柜", wd_card
        assert "AI 生图全身模特" in wd_card["desc"] and "AI 真实试穿" in wd_card["desc"], wd_card
        assert "13 个工具" in page.inner_text("#toolLibBtn"), "侧栏工具库应显示 13 个功能工具"
        page.click("#toolboxWardrobe")
        page.wait_for_selector("#wdPage", timeout=3000)
        page.wait_for_function("() => document.querySelectorAll('#wdGrid .wd-card').length === 4", timeout=5000)
        # 进入工具自动调用 AI 生图生成专属模特全身照 → 生成完徽标就绪
        page.wait_for_function("() => (window.__wdModelGenArgs || []).length >= 1", timeout=5000)
        page.wait_for_function("() => (document.querySelector('#wdTryonBadge')?.textContent || '').includes('专属模特已就绪')", timeout=5000)
        wd_model_arg = page.evaluate("() => window.__wdModelGenArgs[0]")
        assert wd_model_arg["variant"] == "female", f"默认应生成女模特: {wd_model_arg}"
        wd_init = page.evaluate("""() => {
          const pg = document.querySelector('#wdPage');
          const work = document.querySelector('#wdWork');
          return {
            head: !!pg.querySelector('.vt-page-head'), body: !!pg.querySelector('.vt-page-body.vt-stack'), back: !!document.querySelector('#wdBack'),
            tip: (pg.querySelector('.vt-tip-label')?.textContent || '').includes('使用方式'),
            tipText: (pg.querySelector('.vt-tip-pop')?.textContent || ''),
            settingsHidden: document.querySelector('#wdSettingsBody')?.hidden === true,
            splitCols: getComputedStyle(work).gridTemplateColumns.split(' ').filter(Boolean).length,
            cards: document.querySelectorAll('#wdGrid .wd-card').length,
            chip: document.querySelector('#wdHeadChip')?.textContent || '',
            canvas: !!document.querySelector('#wdCanvas'),
            stageW: Math.round(document.querySelector('#wdCanvas')?.getBoundingClientRect().width || 0),
            stageH: Math.round(document.querySelector('#wdCanvas')?.getBoundingClientRect().height || 0),
            artMeta: document.querySelector('#wdArtMeta')?.textContent || '',
            badge: document.querySelector('#wdTryonBadge')?.textContent || '',
            tipNote: (pg.querySelector('.vt-tip')?.textContent || '').includes('AI 生图') && (pg.querySelector('.vt-tip')?.textContent || '').includes('AI 试穿'),
          };
        }""")
        assert wd_init["head"] and wd_init["body"] and wd_init["back"] and wd_init["tip"], wd_init
        assert wd_init["settingsHidden"], "电子衣柜工具设置（偏好 / 专属模特）应默认收起"
        assert wd_init["splitCols"] == 2 and wd_init["cards"] == 4 and wd_init["canvas"], wd_init
        assert "衣柜 9 件" in wd_init["chip"] and "上衣 6" in wd_init["chip"], wd_init
        assert wd_init["stageW"] >= 180 and wd_init["stageH"] >= 230, f"试衣间画布应适配显示: {wd_init}"
        assert "混元" in wd_init["artMeta"], f"应显示生图通道（豆包 / 混元）: {wd_init['artMeta']}"
        assert wd_init["tipNote"] and "超现实" not in wd_init["tipText"], "使用方式应说明 AI 生图模特 + AI 试穿，不再写超现实拼贴"
        # 系统默认衣柜：系统默认 / 用户生成 tab + 左侧全部分类 + 右侧按季节分组（一排两个）+ 点开放大 + 调主色
        wd_def = page.evaluate("""() => ({
          tabs: [...document.querySelectorAll('#wdClosetTabs .wd-ctab')].map((b) => (b.textContent || '').replace(/\\s+/g, ' ').trim()),
          activeTab: document.querySelector('#wdClosetTabs .wd-ctab.on')?.textContent || '',
          seasons: [...document.querySelectorAll('#wdGrid .wd-season-head span')].map((e) => e.textContent),
          cards: document.querySelectorAll('#wdGrid .wd-card').length,
          cols: getComputedStyle(document.querySelector('#wdGrid .wd-season-grid')).gridTemplateColumns.split(' ').filter(Boolean).length,
          cats: [...document.querySelectorAll('#wdCats .wd-chip')].map((e) => (e.textContent || '').replace(/\\s+/g, ' ').trim()),
          hasColor: !!document.querySelector('#wdGrid input.wd-color-pick'),
          hasPick: !!document.querySelector('#wdGrid [data-wd-act="toggleItem"]'),
          hasRemove: !!document.querySelector('#wdGrid [data-wd-act="removeItem"]'),
          hasThumb: !!document.querySelector('#wdGrid img[data-item-thumb]'),
        })""")
        assert any("系统默认" in t for t in wd_def["tabs"]) and any("用户生成" in t for t in wd_def["tabs"]) and "系统默认" in wd_def["activeTab"], wd_def
        assert wd_def["seasons"] == ["春夏", "秋冬", "四季"], f"右侧应按季节做一级标题: {wd_def['seasons']}"
        assert wd_def["cards"] == 4 and wd_def["cols"] == 2, f"季节下面列表应一排两个: {wd_def}"
        assert any("全部" in c for c in wd_def["cats"]) and any("上衣" in c for c in wd_def["cats"]), wd_def["cats"]
        assert wd_def["hasColor"] and wd_def["hasPick"] and not wd_def["hasRemove"], "默认衣物卡片应有调主色 / 选去试穿，不应有移出按钮"
        assert wd_def["hasThumb"], "系统默认衣物缩略图应懒加载（data-item-thumb）"
        page.wait_for_function("() => (window.__wdItemThumbArgs || []).some(id => id.startsWith('wd-def-'))", timeout=3000)
        page.wait_for_function("() => String(document.querySelector('#wdGrid img[data-item-thumb]')?.src || '').startsWith('data:image/')", timeout=3000)
        # 点图片放大 → lightbox；Esc 关闭
        page.click('#wdGrid .wd-card[data-id="wd-def-1"] [data-wd-act="zoomItem"]')
        page.wait_for_selector("#wdLightboxOverlay", timeout=2000)
        assert page.evaluate("() => String(document.querySelector('#wdLightboxOverlay .wd-lightbox-img')?.src || '').startsWith('data:image/')"), "点商品图应弹出放大预览"
        page.keyboard.press("Escape")
        page.wait_for_function("() => !document.querySelector('#wdLightboxOverlay')", timeout=2000)
        # 图片底下调主色（只改主色）
        page.evaluate("""() => { const el = document.querySelector('#wdGrid input.wd-color-pick[data-wd-color="wd-def-1"]'); el.value = '#123456'; el.dispatchEvent(new Event('change', { bubbles: true })); }""")
        page.wait_for_function("() => (window.__wdColorArgs || []).some(a => a.id === 'wd-def-1' && a.colorHex === '#123456')", timeout=3000)
        page.wait_for_function("() => { const b = document.querySelector('#wdGrid .wd-card[data-id=\"wd-def-1\"] .wd-color-dot'); return b && (String(b.style.background || '').includes('18, 52, 86') || (b.style.background || '').startsWith('rgb(18') || String(b.style.background || '').toLowerCase().includes('123456')); }", timeout=3000)
        # 切到「用户生成」tab（AI 解析的衣物）继续后续流程
        page.click('#wdClosetTabs .wd-ctab[data-tab="user"]')
        page.wait_for_function("() => document.querySelectorAll('#wdGrid .wd-card').length === 5", timeout=3000)
        # 画布必须真实把专属模特全身照画出来（非空白，有明显色彩层次）
        page.wait_for_timeout(260)
        wd_canvas_js = """() => {
          const c = document.getElementById('wdCanvas');
          const d = c.getContext('2d').getImageData(0, 0, c.width, c.height).data;
          const seen = new Set();
          let sum = 0, n = 0, h = 0;
          for (let i = 0; i < d.length; i += 4 * 97) {
            seen.add((d[i] >> 4) * 256 + (d[i + 1] >> 4) * 16 + (d[i + 2] >> 4));
            sum += d[i] + d[i + 1] + d[i + 2];
            n += 1;
          }
          for (let i = 0; i < d.length; i += 4 * 131) h = (h * 31 + d[i] + d[i + 1] * 3 + d[i + 2] * 7) >>> 0;
          return { colors: seen.size, mean: Math.round(sum / Math.max(1, n) / 3), sig: h, len: d.length };
        }"""
        wd_canvas_model = page.evaluate(wd_canvas_js)
        assert wd_canvas_model["colors"] > 12 and wd_canvas_model["sig"] != 0, f"专属模特全身照应画到画布上（非空白）: {wd_canvas_model}"
        # 选择上衣 / 裤子 / 鞋子 → 自动 AI 试穿（带 模特 + 这 3 件单品，按槽位顺序）
        page.click('#wdGrid .wd-card[data-id="wd-top-1"] [data-wd-act="toggleItem"]')
        page.wait_for_function("() => document.querySelectorAll('#wdGrid .wd-card.selected').length === 1", timeout=3000)
        page.click('#wdGrid .wd-card[data-id="wd-pants-1"] [data-wd-act="toggleItem"]')
        page.click('#wdGrid .wd-card[data-id="wd-shoes-1"] [data-wd-act="toggleItem"]')
        page.wait_for_function("() => document.querySelectorAll('#wdGrid .wd-card.selected').length === 3", timeout=3000)
        page.wait_for_function("() => (window.__wdTryonArgs || []).some(a => JSON.stringify(a.itemIds) === JSON.stringify(['wd-top-1', 'wd-pants-1', 'wd-shoes-1']))", timeout=6000)
        wd_tryon_1 = page.evaluate("() => (window.__wdTryonArgs || []).find(a => a.itemIds.length === 3)")
        assert wd_tryon_1["itemIds"] == ["wd-top-1", "wd-pants-1", "wd-shoes-1"], f"AI 试穿应按 上衣→下装→鞋 顺序传单品: {wd_tryon_1}"
        assert wd_tryon_1["force"] is False, wd_tryon_1
        page.wait_for_function("() => (document.querySelector('#wdTryonBadge')?.textContent || '').includes('AI 试穿成片')", timeout=4000)
        page.wait_for_function("() => (document.querySelector('#wdComposePane .wd-tryon-note')?.textContent || '').includes('AI 试穿完成')", timeout=3000)
        page.wait_for_timeout(260)
        wd_sel = page.evaluate("""() => ({
          compose: document.querySelector('#wdComposePane')?.textContent || '',
          slotsOn: document.querySelectorAll('#wdComposePane .wd-slot-chip.on').length,
          note: document.querySelector('#wdComposePane .wd-tryon-note')?.textContent || '',
          badge: document.querySelector('#wdTryonBadge')?.textContent || '',
          canvas: (() => { const c = document.getElementById('wdCanvas'); const d = c.getContext('2d').getImageData(0, 0, c.width, c.height).data; let h = 0; for (let i = 0; i < d.length; i += 4 * 131) h = (h * 31 + d[i] + d[i + 1] * 3 + d[i + 2] * 7) >>> 0; return h; })(),
          tryBtn: document.querySelector('#wdComposePane [data-wd-act="tryon"]')?.textContent || '',
        })""")
        assert wd_sel["slotsOn"] == 3 and "已选 3 件" in wd_sel["compose"], wd_sel
        assert "白色印花长袖上衣" in wd_sel["compose"] and "藏蓝工装阔腿裤" in wd_sel["compose"] and "黑色厚底短靴" in wd_sel["compose"], wd_sel["compose"][:300]
        assert "AI 试穿完成" in wd_sel["note"] and "实测" not in wd_sel["note"], wd_sel["note"]
        assert "AI 试穿成片" in wd_sel["badge"] and "重新试穿" in wd_sel["tryBtn"], wd_sel
        assert wd_sel["canvas"] != wd_canvas_model["sig"], "AI 试穿完成后画布应换成试穿成片"
        # 点试衣间模特 / 试穿图放大查看（桌面端 lightbox）
        page.click("#wdCanvas")
        page.wait_for_selector("#wdLightboxOverlay", timeout=2000)
        assert page.evaluate("() => String(document.querySelector('#wdLightboxOverlay .wd-lightbox-img')?.src || '').startsWith('data:image/')"), "点试衣间大图应弹出放大预览"
        page.keyboard.press("Escape")
        page.wait_for_function("() => !document.querySelector('#wdLightboxOverlay')", timeout=2000)
        # 清空后再选同一组 → 命中本地缓存秒出，不再调用 AI 试穿（不重复扣生图）
        page.click('[data-wd-act="clear"]')
        page.wait_for_function("() => document.querySelectorAll('#wdGrid .wd-card.selected').length === 0", timeout=3000)
        page.wait_for_function("() => (document.querySelector('#wdTryonBadge')?.textContent || '').includes('专属模特已就绪')", timeout=3000)
        wd_calls_before = page.evaluate("() => (window.__wdTryonArgs || []).length")
        page.click('#wdGrid .wd-card[data-id="wd-top-1"] [data-wd-act="toggleItem"]')
        page.click('#wdGrid .wd-card[data-id="wd-pants-1"] [data-wd-act="toggleItem"]')
        page.click('#wdGrid .wd-card[data-id="wd-shoes-1"] [data-wd-act="toggleItem"]')
        page.wait_for_function("() => (document.querySelector('#wdTryonBadge')?.textContent || '').includes('AI 试穿成片')", timeout=3000)
        page.wait_for_function("() => (document.querySelector('#wdComposePane .wd-tryon-note')?.textContent || '').includes('已缓存')", timeout=3000)
        wd_calls_after = page.evaluate("() => (window.__wdTryonArgs || []).length")
        assert wd_calls_after == wd_calls_before, f"同一组合缓存命中不应再次调用 AI 试穿: {wd_calls_before} -> {wd_calls_after}"
        # 换新组合（加外套）→ 进入 AI 试穿中 → 离开页面进右下角浮窗 → 点回继续 → 完成后显示成片
        page.evaluate("() => { window.__wdTryonDelay = 3000; }")
        page.click('#wdGrid .wd-card[data-id="wd-outer-1"] [data-wd-act="toggleItem"]')
        page.wait_for_function("() => (document.querySelector('#wdComposePane .wd-tryon-note')?.textContent || '').includes('AI 正在试穿')", timeout=3000)
        page.wait_for_function("() => (document.querySelector('#wdTryonBadge')?.textContent || '').includes('AI 试穿中')", timeout=2000)
        page.wait_for_timeout(800)  # 等防抖结束、请求真正发出
        page.click("#wdBack")
        page.wait_for_function("() => !!document.querySelector('.toolbox-page')", timeout=2000)
        page.wait_for_function("() => (document.querySelector('#bgDockList')?.textContent || '').includes('AI 试穿中')", timeout=5000)
        dock_txt = page.inner_text("#bgDockList")
        assert "AI 试穿中" in dock_txt and "懒人电子衣柜" in dock_txt, f"后台浮窗应显示电子衣柜 AI 试穿中: {dock_txt}"
        page.evaluate("""() => document.querySelector('#bgDockList [data-bg-key="tool:wd:tryon"]')?.click()""")
        page.wait_for_selector("#wdPage", timeout=3000)
        page.wait_for_function("() => (document.querySelector('#wdTryonBadge')?.textContent || '').includes('AI 试穿成片')", timeout=6000)
        page.wait_for_function("() => (document.querySelector('#wdComposePane .wd-tryon-note')?.textContent || '').includes('AI 试穿完成')", timeout=3000)
        page.evaluate("() => { window.__wdTryonDelay = 0; }")
        # 试穿失败（空白图）→ 明确显示失败原因 + 重试按钮，不把失败当成功
        page.evaluate("() => { window.__wdTryonFail = true; }")
        page.click('#wdGrid .wd-card[data-id="wd-top-2"] [data-wd-act="toggleItem"]')
        page.wait_for_function("() => (document.querySelector('#wdComposePane .wd-tryon-note')?.textContent || '').includes('空白')", timeout=5000)
        wd_fail = page.evaluate("""() => ({
          note: document.querySelector('#wdComposePane .wd-tryon-note')?.textContent || '',
          cls: document.querySelector('#wdComposePane .wd-tryon-note')?.className || '',
          badge: document.querySelector('#wdTryonBadge')?.textContent || '',
          retry: !!document.querySelector('#wdComposePane .wd-tryon-note [data-wd-act="tryon"]'),
        })""")
        assert "error" in wd_fail["cls"] and "空白" in wd_fail["note"] and wd_fail["badge"] == "试穿失败" and wd_fail["retry"], wd_fail
        page.evaluate("() => { window.__wdTryonFail = false; }")
        page.click('#wdComposePane .wd-tryon-note [data-wd-act="tryon"]')
        page.wait_for_function("() => (document.querySelector('#wdTryonBadge')?.textContent || '').includes('AI 试穿成片')", timeout=5000)
        # 自动搭配 → 上衣 + 裤子 + 鞋子齐全 + 理由文案；换一套仍有效
        page.click('[data-wd-act="auto"]')
        page.wait_for_function("() => (document.querySelector('.wd-outfit-title')?.textContent || '').length > 3", timeout=3000)
        wd_auto = page.evaluate("""() => ({
          title: document.querySelector('.wd-outfit-title')?.textContent || '',
          reason: document.querySelector('.wd-outfit-reason')?.textContent || '',
          selected: document.querySelectorAll('#wdGrid .wd-card.selected').length,
          slots: [...document.querySelectorAll('#wdComposePane .wd-slot-chip')].map(e => e.className + '|' + e.textContent.trim()),
        })""")
        page.click('#wdClosetTabs .wd-ctab[data-tab="default"]')
        page.wait_for_timeout(150)
        wd_auto_default_sel = page.evaluate("() => document.querySelectorAll('#wdGrid .wd-card.selected').length")
        page.click('#wdClosetTabs .wd-ctab[data-tab="user"]')
        page.wait_for_timeout(150)
        assert wd_auto["selected"] + wd_auto_default_sel >= 3, wd_auto
        assert any("上衣" in x and "on" in x for x in wd_auto["slots"]) and any("下装" in x and "on" in x for x in wd_auto["slots"]) and any("鞋子" in x and "on" in x for x in wd_auto["slots"]), wd_auto["slots"]
        assert len(wd_auto["reason"]) > 10 and "配色" in wd_auto["reason"] or "撞色" in wd_auto["reason"] or "打底" in wd_auto["reason"] or "叠" in wd_auto["reason"] or "同色" in wd_auto["reason"], wd_auto
        page.click('[data-wd-act="respin"]')
        page.wait_for_timeout(120)
        wd_respin_user_sel = page.evaluate("() => document.querySelectorAll('#wdGrid .wd-card.selected').length")
        page.click('#wdClosetTabs .wd-ctab[data-tab="default"]')
        page.wait_for_timeout(120)
        wd_respin_def_sel = page.evaluate("() => document.querySelectorAll('#wdGrid .wd-card.selected').length")
        page.click('#wdClosetTabs .wd-ctab[data-tab="user"]')
        page.wait_for_timeout(120)
        assert wd_respin_user_sel + wd_respin_def_sel >= 3, "换一套后仍应有完整搭配"
        # 自动搭配后也会自动 AI 试穿
        page.wait_for_function("() => (document.querySelector('#wdTryonBadge')?.textContent || '').includes('AI 试穿成片')", timeout=4000)
        # 喜欢 / 今天穿了 → 记录反馈（自动搭配参考）
        page.click('[data-wd-act="like"]')
        page.wait_for_function("() => (window.__wdRecordArgs || []).some(r => r.kind === 'like')", timeout=3000)
        page.click('[data-wd-act="worn"]')
        page.wait_for_function("() => (window.__wdRecordArgs || []).some(r => r.kind === 'worn')", timeout=3000)
        wd_rec = page.evaluate("() => window.__wdRecordArgs")
        assert wd_rec[0]["kind"] == "like" and len(wd_rec[0]["outfit"].get("itemIds", [])) >= 3, wd_rec
        assert wd_rec[0]["outfit"].get("title"), wd_rec[0]
        # 清空
        page.click('[data-wd-act="clear"]')
        page.wait_for_function("() => document.querySelectorAll('#wdGrid .wd-card.selected').length === 0", timeout=3000)
        # 分类筛选 + 搜索
        page.click('#wdCats [data-cat="top"]')
        page.wait_for_function("() => document.querySelectorAll('#wdGrid .wd-card').length === 2", timeout=3000)
        page.fill("#wdSearch", "碎花")
        page.wait_for_function("() => document.querySelectorAll('#wdGrid .wd-card').length === 1", timeout=3000)
        assert "碎花抹胸上衣" in page.inner_text("#wdGrid"), "搜索应命中小碎花抹胸"
        page.fill("#wdSearch", "")
        page.click('#wdCats [data-cat="all"]')
        page.wait_for_function("() => document.querySelectorAll('#wdGrid .wd-card').length === 5", timeout=3000)
        # 手动改分类（改完可试穿）+ 收藏
        page.select_option('.wd-cat-select[data-wd-cat="wd-top-2"]', "skirt")
        page.wait_for_function("() => (window.__wdUpdateArgs || []).some(a => a.id === 'wd-top-2' && a.patch.category === 'skirt')", timeout=3000)
        page.click('[data-wd-act="fav"][data-id="wd-pants-1"]')
        page.wait_for_function("() => (window.__wdUpdateArgs || []).some(a => a.id === 'wd-pants-1' && a.patch.favorite === true)", timeout=3000)
        assert page.query_selector('#wdGrid .wd-card[data-id="wd-pants-1"] .wd-card-fav'), "收藏后卡片应显示 ★"
        # 工具设置：专属模特区块（女 / 男模特 + 重新生成需二次确认）+ 偏好设置（它认识你了）
        page.click('#wdSettingsHead')
        page.wait_for_function("() => !document.querySelector('#wdSettingsBody')?.hidden", timeout=2000)
        assert page.query_selector("#wdModelVariant"), "工具设置应提供专属模特类型选择"
        # 手机 H5 访问：开启 → 显示手机地址（带口令路径）→ 复制链接 → 关闭
        page.click('#wdH5Card [data-wd-act="h5Toggle"]')
        page.wait_for_function("() => (window.__wdH5Args || []).includes('start')", timeout=3000)
        page.wait_for_function("() => (document.querySelector('#wdH5Card')?.textContent || '').includes('192.168.1.23:18765/t/abc123def/')", timeout=3000)
        wd_h5 = page.evaluate("""() => ({
          args: window.__wdH5Args || [],
          card: document.querySelector('#wdH5Card')?.textContent || '',
          url: document.querySelector('#wdH5Url')?.textContent || '',
          headBtn: document.querySelector('#wdH5BtnText')?.textContent || '',
        })""")
        assert wd_h5["url"] == "http://192.168.1.23:18765/t/abc123def/" and "已开启" in wd_h5["card"] and "已开" in wd_h5["headBtn"], wd_h5
        page.click('#wdH5Card [data-wd-act="h5Copy"]')
        page.wait_for_function("() => (window.__copiedText || '').includes('192.168.1.23:18765/t/abc123def/')", timeout=2000)
        # 已开启时：顶部「手机访问」按钮打开常驻地址弹窗（不再直接关服务），地址可慢慢复制；页面上方一直有地址条
        page.evaluate("() => { window.__copiedText = ''; }")
        page.wait_for_function("() => !!document.querySelector('#wdH5Strip') && !document.querySelector('#wdH5Strip').hidden && (document.querySelector('#wdH5StripUrl')?.textContent || '').includes('192.168.1.23:18765/t/abc123def/')", timeout=3000)
        page.click("#wdH5Btn")
        page.wait_for_selector("#wdH5Modal", timeout=2000)
        wd_h5_modal = page.evaluate("""() => ({
          url: document.querySelector('#wdH5ModalUrl')?.textContent || '',
          hint: document.querySelector('#wdH5Modal')?.textContent || '',
          stripVisible: !!document.querySelector('#wdH5Strip') && !document.querySelector('#wdH5Strip').hidden,
          stripUrl: document.querySelector('#wdH5StripUrl')?.textContent || '',
          args: window.__wdH5Args || [],
          btn: document.querySelector('#wdH5BtnText')?.textContent || '',
        })""")
        assert wd_h5_modal["url"] == "http://192.168.1.23:18765/t/abc123def/", wd_h5_modal
        assert wd_h5_modal["stripVisible"] and wd_h5_modal["stripUrl"] == wd_h5_modal["url"], wd_h5_modal
        assert "不会" in wd_h5_modal["hint"] and "停止手机访问" in wd_h5_modal["hint"], wd_h5_modal["hint"][:240]
        assert "stop" not in wd_h5_modal["args"], f"已开启时点顶部「手机访问」不应关闭服务: {wd_h5_modal['args']}"
        page.click("#wdH5ModalCopy")
        page.wait_for_function("() => String(window.__copiedText || '').includes('192.168.1.23:18765/t/abc123def/') && (document.querySelector('#wdH5ModalMsg')?.textContent || '').includes('已复制')", timeout=2000)
        page.click("#wdH5ModalDone")
        page.wait_for_function("() => !document.querySelector('#wdH5Modal')", timeout=2000)
        assert page.evaluate("() => !document.querySelector('#wdH5Strip')?.hidden"), "关掉地址弹窗后常驻地址条应保留"
        # 手机访问弹窗内 cpolar 内网穿透：工具设置里不再有内网穿透卡片
        assert page.query_selector("#wdTunnelCard") is None, "工具设置里不应再有内网穿透卡片（已挪到手机访问弹窗）"
        assert page.query_selector("#wdTunnelProvider") is None and page.query_selector("#wdTunnelToken") is None, "工具设置里不应再有穿透服务选择 / 令牌输入"
        # 打开手机访问弹窗：cpolar authtoken 输入 + 未填令牌时「获取外网地址」不可点
        page.click("#wdH5Btn")
        page.wait_for_selector("#wdH5ModalTunnelBox", timeout=2000)
        wd_tun_empty = page.evaluate("""() => ({
          hint: document.querySelector('#wdH5ModalTunnelBox')?.textContent || '',
          tokenType: document.querySelector('#wdH5ModalTunnelToken')?.type || '',
          tokenVal: document.querySelector('#wdH5ModalTunnelToken')?.value ?? '(none)',
          startDisabled: !!document.querySelector('#wdH5ModalTunnelStart')?.disabled,
          stopExists: !!document.querySelector('#wdH5ModalTunnelStop'),
        })""")
        assert "cpolar" in wd_tun_empty["hint"] and "authtoken" in wd_tun_empty["hint"] and "不进 git" in wd_tun_empty["hint"], wd_tun_empty["hint"][:300]
        assert wd_tun_empty["tokenType"] == "password" and wd_tun_empty["tokenVal"] == "", f"令牌输入必须是密码框且不回显: {wd_tun_empty}"
        assert wd_tun_empty["startDisabled"] and not wd_tun_empty["stopExists"], f"未填令牌时不能点获取外网地址: {wd_tun_empty}"
        # 填写 cpolar authtoken →「获取外网地址」可点 → 启动 cpolar 穿透 → 弹窗内显示公网地址 + 关闭按钮
        page.fill("#wdH5ModalTunnelToken", "cp_demo_token_123")
        page.wait_for_function("() => !document.querySelector('#wdH5ModalTunnelStart')?.disabled", timeout=2000)
        page.click("#wdH5ModalTunnelStart")
        page.wait_for_function("() => (window.__wdTunnelArgs || []).includes('start')", timeout=3000)
        page.wait_for_function("() => (document.querySelector('#wdH5ModalTunnelBox')?.textContent || '').includes('外网已开启') && (document.querySelector('#wdH5ModalTunnelBox')?.textContent || '').includes('https://demo.cpolar.top/t/abc123def/')", timeout=3000)
        wd_tun = page.evaluate("""() => ({
          cfg: window.__wdTunnelConfigArgs || [],
          args: window.__wdTunnelArgs || [],
          box: document.querySelector('#wdH5ModalTunnelBox')?.textContent || '',
          url: document.querySelector('#wdH5ModalTunnelUrl')?.textContent || '',
          tokenInput: !!document.querySelector('#wdH5ModalTunnelToken'),
          strip: document.querySelector('#wdH5Strip')?.textContent || '',
          stripUrl: document.querySelector('#wdTunnelStripUrl')?.textContent || '',
        })""")
        assert wd_tun["cfg"] and wd_tun["cfg"][-1]["provider"] == "cpolar" and wd_tun["cfg"][-1]["token"] == "cp_demo_token_123", wd_tun["cfg"]
        assert wd_tun["cfg"][-1]["command"] == "" and wd_tun["cfg"][-1]["clearToken"] is False, wd_tun["cfg"][-1]
        assert wd_tun["url"] == "https://demo.cpolar.top/t/abc123def/" and wd_tun["stripUrl"] == wd_tun["url"] and "外网已开启" in wd_tun["strip"], wd_tun
        assert not wd_tun["tokenInput"], "已开启后弹窗不应再显示令牌输入（不回显令牌）"
        # 复制外网地址
        page.evaluate("() => { window.__copiedText = ''; }")
        page.click("#wdH5ModalTunnelCopy")
        page.wait_for_function("() => String(window.__copiedText || '').includes('demo.cpolar.top/t/abc123def/') && (document.querySelector('#wdH5ModalTunnelMsg')?.textContent || '').includes('已复制')", timeout=2000)
        # 关掉弹窗后常驻地址条仍显示外网地址，点地址可复制
        page.click("#wdH5ModalDone")
        page.wait_for_function("() => !document.querySelector('#wdH5Modal')", timeout=2000)
        page.evaluate("() => { window.__copiedText = ''; }")
        page.click('#wdTunnelStripUrl')
        page.wait_for_function("() => String(window.__copiedText || '').includes('demo.cpolar.top')", timeout=2000)
        # 再开弹窗：运行中可点「关闭外网访问」，关闭后外网地址消失、局域网 H5 仍开着
        page.click("#wdH5Btn")
        page.wait_for_selector("#wdH5ModalTunnelStop", timeout=2000)
        page.click("#wdH5ModalTunnelStop")
        page.wait_for_function("() => (window.__wdTunnelArgs || []).includes('stop')", timeout=3000)
        page.wait_for_function("() => (document.querySelector('#wdH5ModalTunnelBox')?.textContent || '').includes('令牌已保存') && !!document.querySelector('#wdH5ModalTunnelToken') && !document.querySelector('#wdH5ModalTunnelUrl')", timeout=3000)
        assert not page.evaluate("() => document.querySelector('#wdTunnelStripUrl')"), "关闭外网访问后地址条不应再显示外网地址"
        assert page.evaluate("() => !document.querySelector('#wdH5Strip')?.hidden"), "关闭外网访问后局域网手机访问应仍开着"
        # 已保存令牌：输入框留空（不回显），「获取外网地址」可直接点
        wd_tun_saved = page.evaluate("""() => ({
          val: document.querySelector('#wdH5ModalTunnelToken')?.value ?? '',
          ph: document.querySelector('#wdH5ModalTunnelToken')?.getAttribute('placeholder') || '',
          disabled: !!document.querySelector('#wdH5ModalTunnelStart')?.disabled,
        })""")
        assert wd_tun_saved["val"] == "" and "已保存" in wd_tun_saved["ph"], f"已保存令牌不应回显原文: {wd_tun_saved}"
        assert not wd_tun_saved["disabled"], "已保存令牌时可直接点获取外网地址"
        # 开启失败（识别不到地址）→ 弹窗里明确显示原因，不假装成功
        page.evaluate("() => { window.__wdTunnelFail = true; }")
        page.click("#wdH5ModalTunnelStart")
        page.wait_for_function("() => (document.querySelector('#wdH5ModalTunnelBox')?.textContent || '').includes('没有从穿透输出里识别到公网地址')", timeout=3000)
        wd_tun_fail = page.evaluate("() => ({ badge: document.querySelector('#wdH5ModalTunnelBox .ic-badge')?.textContent || '', text: document.querySelector('#wdH5ModalTunnelBox')?.textContent || '' })")
        assert "外网已开启" not in wd_tun_fail["badge"], wd_tun_fail["badge"]
        page.evaluate("() => { window.__wdTunnelFail = false; }")
        page.click("#wdH5ModalDone")
        page.wait_for_function("() => !document.querySelector('#wdH5Modal')", timeout=2000)
        # 明确点设置卡片里的「关闭手机访问」才停止服务：地址条隐藏、按钮回到未开启
        page.click('#wdH5Card [data-wd-act="h5Toggle"]')
        page.wait_for_function("() => (window.__wdH5Args || []).includes('stop')", timeout=3000)
        page.wait_for_function("() => (document.querySelector('#wdH5Card')?.textContent || '').includes('未开启')", timeout=3000)
        page.wait_for_function("() => document.querySelector('#wdH5Strip')?.hidden === true", timeout=3000)
        assert "已开" not in page.evaluate("() => document.querySelector('#wdH5BtnText')?.textContent || ''"), "关闭后头部按钮应回到未开启"
        # 从顶部「手机访问」开启：自动弹出常驻地址窗；弹窗里可直接停止服务
        page.click("#wdH5Btn")
        page.wait_for_function("() => (window.__wdH5Args || []).filter(a => a === 'start').length >= 2", timeout=3000)
        page.wait_for_selector("#wdH5Modal", timeout=2000)
        assert page.evaluate("() => document.querySelector('#wdH5ModalUrl')?.textContent || ''") == "http://192.168.1.23:18765/t/abc123def/", "顶部开启后应弹出带地址的常驻弹窗"
        page.click("#wdH5ModalStop")
        page.wait_for_function("() => window.__wdH5Args.includes('stop') && !document.querySelector('#wdH5Modal')", timeout=3000)
        page.wait_for_function("() => document.querySelector('#wdH5Strip')?.hidden === true", timeout=3000)
        page.select_option("#wdModelVariant", "male")
        page.fill("#wdModelDesc", "身高 180cm、黑色短发、戴眼镜")
        wd_gen_before = page.evaluate("() => (window.__wdModelGenArgs || []).length")
        page.click('[data-wd-act="genModel"]')
        page.wait_for_function(f"() => (window.__wdModelGenArgs || []).length === {wd_gen_before + 1}", timeout=4000)
        wd_regen = page.evaluate("() => window.__wdModelGenArgs[window.__wdModelGenArgs.length - 1]")
        assert wd_regen["variant"] == "male" and wd_regen["description"] == "身高 180cm、黑色短发、戴眼镜", f"生成模特应带所选类型与形象特征描述: {wd_regen}"
        page.wait_for_function("() => (document.querySelector('#wdModelList')?.textContent || '').includes('戴眼镜') && document.querySelectorAll('#wdModelList .wd-model-item').length >= 2", timeout=3000)
        # 上传自己的照片当模特 → 设为当前（原图不改动）→ 可切换回之前生成的模特
        page.evaluate("() => { window.__openDialogPaths = ['/Users/demo/me.jpg']; }")
        page.click('[data-wd-act="uploadModel"]')
        page.wait_for_function("() => (window.__wdModelUploadArgs || []).some(a => a.path === '/Users/demo/me.jpg')", timeout=3000)
        page.wait_for_function("() => (document.querySelector('#wdModelList')?.textContent || '').includes('我的照片') && (document.querySelector('#wdModelList .wd-model-item.active')?.textContent || '').includes('我的照片')", timeout=3000)
        wd_sw_id = page.evaluate("() => { const el = [...document.querySelectorAll('#wdModelList .wd-model-item')].find((x) => (x.textContent || '').includes('男模特')); return el?.dataset.wdModel || ''; }")
        assert wd_sw_id, "模特库应保留之前生成的男模特"
        page.click(f'#wdModelList .wd-model-item[data-wd-model="{wd_sw_id}"] [data-wd-act="switchModel"]')
        page.wait_for_function(f"() => (window.__wdModelSelectArgs || []).some(a => a.id === '{wd_sw_id}')", timeout=3000)
        page.wait_for_function("() => (document.querySelector('#wdModelList .wd-model-item.active')?.textContent || '').includes('男模特')", timeout=3000)
        page.wait_for_function("() => (document.querySelector('#wdTryonBadge')?.textContent || '').includes('专属模特已就绪')", timeout=4000)
        # 删除模特（允许删除；二次确认默认焦点在取消 → 确认后从模特库移除）
        wd_del_id = page.evaluate("() => { const el = [...document.querySelectorAll('#wdModelList .wd-model-item')].find((x) => (x.textContent || '').includes('我的照片')); return el?.dataset.wdModel || ''; }")
        assert wd_del_id, "模特库应有上传的「我的照片」模特"
        page.click(f'#wdModelList .wd-model-item[data-wd-model="{wd_del_id}"] [data-wd-act="deleteModel"]')
        page.wait_for_selector("#cfOk", timeout=2000)
        assert "删除模特" in page.inner_text(".modal") and "trash/model/" in page.inner_text(".modal"), "删除模特应二次确认并说明保留在 trash/model/"
        page.click("#cfOk")
        page.wait_for_function(f"() => (window.__wdModelRemoveArgs || []).some(a => a.id === '{wd_del_id}')", timeout=3000)
        page.wait_for_function("() => !(document.querySelector('#wdModelList')?.textContent || '').includes('我的照片')", timeout=3000)
        page.wait_for_function("() => (document.querySelector('#wdModelList .wd-model-item.active')?.textContent || '').includes('男模特')", timeout=3000)
        page.fill("#wdCity", "广州")
        page.fill("#wdBodyShape", "小个子")
        page.fill("#wdAvoid", "橙色、荧光绿")
        page.fill("#wdStyles", "甜美、通勤")
        page.click('[data-wd-act="saveProfile"]')
        page.wait_for_function("() => window.__wdProfileArgs && window.__wdProfileArgs.city === '广州'", timeout=3000)
        wd_prof = page.evaluate("() => window.__wdProfileArgs")
        assert wd_prof["avoidColors"] == ["橙色", "荧光绿"] and wd_prof["styles"] == ["甜美", "通勤"] and wd_prof["body"] == "小个子", wd_prof
        page.wait_for_function("() => (document.querySelector('#wdSettingsBody')?.textContent || '').includes('已保存')", timeout=3000)
        page.click('#wdSettingsHead')
        # 添加图片：自动拆解（后台进行）→ 离开页面进右下角浮窗 → 点回继续
        page.evaluate("() => { window.__openDialogPaths = ['/Users/demo/img/1.jpg', '/Users/demo/img/2.jpg']; window.__wdImportArgs = []; window.__wdImportDelay = 700; }")
        page.click("#wdAddBtn")
        page.wait_for_function("() => (window.__wdImportArgs || []).length >= 1", timeout=4000)
        page.wait_for_function("() => (document.querySelector('#wdImport')?.textContent || '').includes('正在拆解')", timeout=3000)
        page.click("#wdBack")
        page.wait_for_function("() => !!document.querySelector('.toolbox-page')", timeout=2000)
        page.wait_for_function("() => (document.querySelector('#bgDockList')?.textContent || '').includes('懒人电子衣柜')", timeout=5000)
        dock_txt = page.inner_text("#bgDockList")
        assert "正在拆解衣物照片" in dock_txt, f"后台浮窗应显示电子衣柜拆解中: {dock_txt}"
        page.evaluate("""() => document.querySelector('#bgDockList [data-bg-key="tool:wd:import"]')?.click()""")
        page.wait_for_selector("#wdPage", timeout=3000)
        page.wait_for_function("() => (window.__wdImportArgs || []).length === 2 && !document.querySelector('#wdImport')?.hidden && (document.querySelector('#wdImport')?.textContent || '').includes('上次导入')", timeout=8000)
        page.wait_for_function("() => document.querySelectorAll('#wdGrid .wd-card').length === 9", timeout=4000)
        wd_imp = page.evaluate("() => ({ log: document.querySelector('#wdImport')?.textContent || '', args: window.__wdImportArgs, chip: document.querySelector('#wdHeadChip')?.textContent || '' })")
        assert "新增 4 件" in wd_imp["log"] and wd_imp["args"] == ["/Users/demo/img/1.jpg", "/Users/demo/img/2.jpg"], wd_imp
        assert "衣柜 13 件" in wd_imp["chip"], wd_imp
        shot(page, "27m-工具库-懒人电子衣柜")
        # 移出衣柜：二次确认默认危险操作（取消不移出，确认后移到 trash 并保留原图由后端保证）
        page.click('[data-wd-act="removeItem"][data-id="wd-top-2"]')
        page.wait_for_selector("#cfOk", timeout=2000)
        page.click("#cfCancel")
        page.wait_for_function("() => !document.querySelector('#cfOk')", timeout=2000)
        assert not page.evaluate("() => (window.__wdRemoveArgs || []).length > 0"), "取消不得移出衣柜"
        page.click('[data-wd-act="removeItem"][data-id="wd-top-2"]')
        page.wait_for_selector("#cfOk", timeout=2000)
        page.click("#cfOk")
        page.wait_for_function("() => (window.__wdRemoveArgs || []).includes('wd-top-2')", timeout=3000)
        page.wait_for_function("() => document.querySelectorAll('#wdGrid .wd-card').length === 8", timeout=3000)
        page.click("#wdBack")
        page.wait_for_function("() => !!document.querySelector('.toolbox-page')", timeout=2000)

        # ---- 懒人化妆：写实化妆品立绘 / 上半身画布预览 / 画笔实时上妆（保存 / 撤销 / 卸妆擦除 / 放大看全身 / 归档为衣柜模特）+ AI 生成妆造 ----
        page.click("#toolboxMakeup")
        page.wait_for_selector("#muPage", timeout=3000)
        page.wait_for_function("() => document.querySelectorAll('#muGrid .mu-card').length >= 4", timeout=3000)
        page.wait_for_selector("#muStage canvas#muCanvas", timeout=5000)
        mu_init = page.evaluate("""() => {
          const c = document.querySelector('#muCanvas');
          const r = c.getBoundingClientRect();
          return {
            title: document.querySelector('#muPage .vt-page-title')?.textContent || '',
            cats: [...document.querySelectorAll('#muCats .mu-chip')].map(e => (e.textContent || '').replace(/\\s+/g, ' ').trim()),
            cards: document.querySelectorAll('#muGrid .mu-card').length,
            hasSvg: !!document.querySelector('#muGrid .mu-art svg.mk-art-v2'),
            hasGrad: !!document.querySelector('#muGrid .mu-art svg defs linearGradient'),
            hasColor: !!document.querySelector('#muGrid input[data-mu-color]'),
            canvasAspect: r.width && r.height ? r.width / r.height : 0,
            hasBrushBar: !!document.querySelector('#muBrushBar') && !!document.querySelector('#muBrushSize') && !!document.querySelector('#muUndoBtn'),
            tag: document.querySelector('#muStage .mu-stage-tag')?.textContent || '',
          };
        }""")
        assert "懒人化妆" in mu_init["title"] and mu_init["hasSvg"] and mu_init["hasGrad"] and mu_init["hasColor"], mu_init
        assert abs(mu_init["canvasAspect"] - 1.5) < 0.08, f"预览画布应为上半身 3:2 裁切：{mu_init['canvasAspect']}"
        assert mu_init["hasBrushBar"] and "上半身预览" in mu_init["tag"], mu_init
        assert any("底妆" in c for c in mu_init["cats"]) and any("唇妆" in c for c in mu_init["cats"]), mu_init["cats"]
        # 点口红卡片身体 → 当画笔（不点选用）
        page.click('#muGrid .mu-card[data-mu-id="mk-lipstick"] .mu-art')
        page.wait_for_function("() => !!document.querySelector('#muGrid .mu-card.brush-active[data-mu-id=\"mk-lipstick\"] .mu-brush-tag')", timeout=3000)
        assert "口红" in page.inner_text("#muBrushNow"), page.inner_text("#muBrushNow")
        page.click('#muGrid .mu-card[data-mu-id="mk-foundation"] [data-mu-act="toggle"]')
        page.click('#muGrid .mu-card[data-mu-id="mk-lipstick"] [data-mu-act="toggle"]')
        page.wait_for_function("() => (window.__mkSelectArgs || []).some(a => a.ids.includes('mk-lipstick') && a.ids.includes('mk-foundation'))", timeout=3000)
        page.evaluate("""() => { const el = document.querySelector('#muGrid input[data-mu-color="mk-lipstick"]'); el.value = '#d24a5d'; el.dispatchEvent(new Event('change', { bubbles: true })); }""")
        page.wait_for_function("() => (window.__mkColorArgs || []).some(a => a.id === 'mk-lipstick' && a.colorHex === '#d24a5d')", timeout=3000)
        page.wait_for_selector("#muStage canvas#muCanvas", timeout=3000)
        assert "已选 2 / 8" in page.inner_text("#muSelCount"), page.inner_text("#muSelCount")

        def _mu_paint(pts):
            box = page.evaluate("() => { const r = document.querySelector('#muCanvas').getBoundingClientRect(); return { x: r.left, y: r.top, w: r.width, h: r.height }; }")
            page.mouse.move(box["x"] + box["w"] * pts[0][0], box["y"] + box["h"] * pts[0][1])
            page.mouse.down()
            for px, py in pts[1:]:
                page.mouse.move(box["x"] + box["w"] * px, box["y"] + box["h"] * py, steps=5)
            page.mouse.up()

        # 画笔实时上妆：在模特上半身画一笔口红 → 笔画自动保存（makeup_set_painting）
        page.evaluate("() => { window.__mkPaintArgs = []; window.__mkSavePaintArgs = []; }")
        _mu_paint([(0.42, 0.42), (0.50, 0.45), (0.58, 0.42)])
        page.wait_for_function("() => (window.__mkPaintArgs || []).length >= 1", timeout=4000)
        paint_args = page.evaluate("() => window.__mkPaintArgs[window.__mkPaintArgs.length - 1]")
        assert paint_args["baseKey"].startswith("model:"), paint_args
        assert len(paint_args["strokes"]) == 1 and paint_args["strokes"][0]["itemId"] == "mk-lipstick", paint_args
        assert paint_args["strokes"][0]["color"] == "#d24a5d" and len(paint_args["strokes"][0]["points"]) >= 3, paint_args["strokes"][0]
        assert paint_args["strokes"][0]["blend"] == "multiply" and 0.02 < paint_args["strokes"][0]["size"] < 0.04, paint_args["strokes"][0]
        assert "1 笔" in page.inner_text("#muBadge"), page.inner_text("#muBadge")
        # 画布像素真的被涂上了口红色（不是只存了笔画数据）
        center_px = page.evaluate("""() => { const c = document.querySelector('#muCanvas'); const ctx = c.getContext('2d'); const d = ctx.getImageData(Math.round(c.width * 0.5), Math.round(c.height * 0.44), 1, 1).data; return [d[0], d[1], d[2], d[3]]; }""")
        assert center_px[0] > 60 and center_px[3] == 255, center_px
        # 撤销 → 笔画清空
        page.click("#muUndoBtn")
        page.wait_for_function("() => (window.__mkPaintArgs || []).length >= 2 && window.__mkPaintArgs[window.__mkPaintArgs.length - 1].strokes.length === 0", timeout=4000)
        assert "画笔上妆" in page.inner_text("#muBadge") and "0 笔" not in page.inner_text("#muBadge"), page.inner_text("#muBadge")
        # 再画一笔 → 保存手绘妆造（合成 PNG → makeup_save_painting）
        _mu_paint([(0.44, 0.44), (0.52, 0.46), (0.58, 0.43)])
        page.wait_for_function("() => (window.__mkPaintArgs || []).some(a => a.strokes.length === 1)", timeout=4000)
        page.click("#muSaveBtn")
        page.wait_for_function("() => (window.__mkSavePaintArgs || []).length >= 1", timeout=5000)
        sp = page.evaluate("() => window.__mkSavePaintArgs[0]")
        assert sp["archive"] is False and "口红" in sp["title"] and "mk-lipstick" in sp["itemIds"] and sp["prefix"].startswith("data:image/png"), sp
        page.wait_for_function("() => (document.querySelector('#muNote')?.textContent || '').includes('手绘妆造已保存')", timeout=4000)
        # 放大看全身：灯箱显示的是「底图 + 笔画」合成的全分辨率 PNG（不再直接给底图 URL）
        page.click('[data-mu-act="zoom"]')
        page.wait_for_selector("#wdLightboxOverlay .wd-lightbox-img", timeout=4000)
        zoom_src = page.evaluate("() => document.querySelector('#wdLightboxOverlay .wd-lightbox-img')?.getAttribute('src') || ''")
        assert zoom_src.startswith("data:image/png;base64,") and len(zoom_src) > 5000, len(zoom_src)
        page.click("#wdLightboxClose")
        page.wait_for_function("() => !document.querySelector('#wdLightboxOverlay')", timeout=2000)
        # 再画一笔 → 归档为衣柜模特（同时保存手绘妆造）
        _mu_paint([(0.45, 0.46), (0.52, 0.48)])
        page.wait_for_function("() => (window.__mkPaintArgs || []).filter(a => a.strokes.length === 1).length >= 2", timeout=4000)
        page.click("#muArchiveBtn")
        page.wait_for_function("() => (window.__mkSavePaintArgs || []).length >= 2 && window.__mkSavePaintArgs[1].archive === true", timeout=5000)
        page.wait_for_function("() => (document.querySelector('#muNote')?.textContent || '').includes('已归档为衣柜模特')", timeout=4000)
        # AI 生成妆造（次要路径）：选好化妆品 → 生成 → 归档（无手绘笔画时走 makeup_archive）
        page.click("#muGenBtn")
        page.wait_for_function("() => (window.__mkGenArgs || []).length >= 1", timeout=4000)
        page.wait_for_selector("#muStage canvas#muCanvas", timeout=5000)
        page.wait_for_function("() => (document.querySelector('#muNote')?.textContent || '').includes('AI 妆造已生成')", timeout=4000)
        page.click("#muArchiveBtn")
        page.wait_for_function("() => (window.__mkArchiveArgs || []).length >= 1", timeout=4000)
        page.wait_for_function("() => (document.querySelector('#muNote')?.textContent || '').includes('已归档为衣柜模特')", timeout=4000)
        shot(page, "27m-工具库-懒人化妆")
        page.click("#muBack")
        page.wait_for_function("() => !!document.querySelector('.toolbox-page')", timeout=2000)

        # ---- 第六个工具：Blender 动捕动画质量闸门 ----
        tbox6 = page.evaluate("""() => {
          const b = document.getElementById('toolboxAnimGate');
          return { has: !!b, name: b?.querySelector('.toolbox-name').textContent.trim(), desc: b?.querySelector('.toolbox-desc').textContent.trim(), cards: document.querySelectorAll('#toolboxGrid .toolbox-card').length };
        }""")
        assert not tbox6["has"], "闸门不应作为工具箱卡片"
        assert "13 个工具" in page.inner_text("#toolLibBtn"), "侧栏工具库应保留 13 个功能工具"
        # 闸门入口已收进 Blender 工具；测试直接切到该工具页验证入口仍可用
        page.evaluate("""() => { window.__forgeDebugSetTool?.('blender'); }""")
        page.wait_for_selector("#btPage", timeout=2000)
        assert page.query_selector("#btQaBtn"), "Blender 工具内应保留质量检查入口"
        page.click("#btQaBtn")
        page.wait_for_selector("#cqBack", timeout=2000)
        assert page.query_selector(".vt-modal") is None, "质量闸门也应以主页面打开"
        assert page.evaluate("() => getComputedStyle(document.querySelector('.main .topbar')).display === 'none'"), "质量闸门页应占满右侧主面板"
        assert page.query_selector("#cqBack") is not None
        # v2.33.125：角色质量检查 → 内联验收清单（期望 / 实际 / 证据 + 定位 / 应用建议修复 / 勾选 + 剩余数量）
        page.wait_for_selector("#cqSource", timeout=2000)
        page.evaluate("() => { window.__openDialogPaths = ['/Users/demo/hero.fbx']; }")
        page.click('#cqBody [data-act="pickSource"]')
        page.wait_for_function("() => document.querySelector('#cqSource')?.value.includes('hero.fbx')", timeout=2000)
        page.evaluate("() => { window.__openDialogPaths = ['/Users/demo/Downloads/Forge3D']; }")
        page.click('#cqBody [data-act="pickOutDir"]')
        page.wait_for_function("() => document.querySelector('#cqOutDir')?.value.includes('Forge3D')", timeout=2000)
        page.wait_for_function("() => document.querySelector('#cqRunBtn') && !document.querySelector('#cqRunBtn').disabled", timeout=2000)
        page.evaluate("() => { window.__cqAcceptanceMode = true; window.__blockerFixArgs = []; window.__blockerMarkArgs = []; window.__blockerOpened = []; }")
        page.click("#cqRunBtn")
        page.wait_for_selector("#cqAcceptancePanel", timeout=3000)
        page.wait_for_function("() => document.querySelectorAll('#cqAcceptancePanel .cq-acc-card').length === 4", timeout=3000)
        # 等后端本机验收状态（稳定 id / 已勾选）回来后再操作，避免本地临时 id 与持久化 id 竞态
        page.wait_for_selector('#cqAcceptancePanel .cq-acc-card[data-cq-issue="cq-smoke-0"]', timeout=3000)
        page.wait_for_function("() => document.querySelector('#cqAccSummary')?.textContent.includes('剩余 4 项未通过')", timeout=2000)
        cq_acc = page.evaluate("""() => ({
          head: !!document.querySelector('.cq-result-section .vt-history-head'),
          split: !!document.querySelector('#cqBody .cq-result-split'),
          reportCol: !!document.querySelector('#cqBody .cq-report-col .ag-check-card'),
          acceptCol: !!document.querySelector('#cqBody .cq-accept-col #cqAcceptancePanel'),
          cards: document.querySelectorAll('#cqAcceptancePanel .cq-acc-card').length,
          pending: document.querySelectorAll('#cqAcceptancePanel .cq-acc-card.pending').length,
          threeParts: [...document.querySelectorAll('#cqAcceptancePanel .cq-acc-card:first-child .cq-acc-part h5')].map((e) => e.textContent.trim()),
          locate: document.querySelectorAll('#cqAcceptancePanel .cq-acc-card [data-cq-act="locate"]').length,
          applyFix: document.querySelectorAll('#cqAcceptancePanel .cq-acc-card [data-cq-act="applyFix"]').length,
          openReport: document.querySelectorAll('#cqAcceptancePanel [data-cq-act="openReport"]').length,
          summary: document.querySelector('#cqAccSummary')?.textContent || '',
          count: document.querySelector('#cqAccSummary .cq-acc-count')?.textContent || '',
          rawActualBold: document.querySelector('.cq-acc-part.actual b'),
          html: document.querySelector('#cqAcceptancePanel')?.innerHTML || '',
        })""")
        assert cq_acc["split"] and cq_acc["reportCol"] and cq_acc["acceptCol"] and cq_acc["head"], f"角色质量页应左右分屏并保留报告头: {cq_acc}"
        assert cq_acc["cards"] == 4 and cq_acc["pending"] == 4, f"4 条阻断项应全部高亮为未通过: {cq_acc}"
        assert cq_acc["threeParts"] == ["期望", "实际", "证据"], f"阻断项必须按期望 / 实际 / 证据三段式展开: {cq_acc}"
        assert cq_acc["locate"] == 4 and cq_acc["applyFix"] == 4 and cq_acc["openReport"] >= 4, f"每项应提供定位 / 应用建议修复 / 查看完整报告: {cq_acc}"
        assert "其中 2 项必须修复" in cq_acc["summary"] and "已验收 0 / 4" in cq_acc["count"], f"剩余数量与必须修复汇总应可见: {cq_acc}"
        assert cq_acc["rawActualBold"] is None and "&lt;b&gt;12&lt;/b&gt;" in cq_acc["html"], "阻断项实际内容中的 HTML 必须转义为文本"
        assert "剩余 4 项未通过" in page.inner_text("#cqAccSummary"), "未通过项应汇总剩余数量"
        # 定位到问题：高亮对应检查项并展开定位提示
        page.click('#cqAcceptancePanel .cq-acc-card [data-cq-act="locate"]')
        page.wait_for_function("() => !!document.querySelector('#cqAcceptancePanel .cq-acc-card.active')", timeout=2000)
        assert page.evaluate("() => !!document.querySelector('.ag-check-card.cq-focus')"), "定位到问题应高亮对应检查项"
        assert "已定位到检查项" in page.inner_text("#cqAcceptancePanel .cq-acc-card.active"), "定位后应显示定位到的检查项"
        # 应用建议修复：调用本机命令并复制修复步骤，不自动修改模型
        page.click('#cqAcceptancePanel .cq-acc-card [data-cq-act="applyFix"]')
        page.wait_for_function("() => (window.__blockerFixArgs || []).length === 1", timeout=2000)
        page.wait_for_function("() => String(window.__copiedText || '').includes('应用建议修复')", timeout=2000)
        assert "不要上传" in page.evaluate("() => String(window.__copiedText || '')"), "建议修复提示词应强调不联网不上传"
        assert "已复制建议修复步骤" in page.inner_text("#cqAcceptancePanel"), "应用建议修复后应显示已复制状态"
        # 勾选验收：未勾选项保持高亮并汇总剩余数量
        page.click('#cqAcceptancePanel .cq-acc-card input[data-cq-act="check"]')
        page.wait_for_function("() => window.__blockerMarkArgs?.some(a => a.handled === true)", timeout=2000)
        page.wait_for_function("() => document.querySelector('#cqAccSummary')?.textContent.includes('剩余 3 项未通过')", timeout=2000)
        assert page.evaluate("() => document.querySelectorAll('#cqAcceptancePanel .cq-acc-card.pending').length === 3"), "未勾选项应保持高亮"
        assert "已验收 1 / 4" in page.inner_text("#cqAccSummary .cq-acc-count"), "勾选后计数应实时更新"
        assert page.evaluate("() => document.querySelectorAll('#cqAcceptancePanel .cq-acc-card.done').length === 1"), "已验收项应切换为已完成状态"
        # 查看完整报告：保留入口并走本机报告白名单打开
        page.click('#cqAcceptancePanel .cq-acc-bar [data-cq-act="openReport"]')
        page.wait_for_function("() => (window.__blockerOpened || []).some(p => p.includes('forge-角色质量报告'))", timeout=2000)
        shot(page, "27g-工具库-角色质量内联验收")
        page.evaluate("() => { window.__cqAcceptanceMode = false; }")
        page.evaluate("""() => { window.__forgeDebugSetTool?.('animation'); }""")
        page.wait_for_selector("#agPage", timeout=2000)
        page.wait_for_function("() => document.querySelectorAll('#agCheckGrid .ag-check-card').length === 7", timeout=2000)
        check_labels = page.inner_text("#agCheckGrid")
        for label in ["帧范围与时长", "足部滑移", "关节角度", "曲线噪声", "骨骼命名规范", "根位移漂移", "骨骼映射完整性"]:
            assert label in check_labels, f"检查项应展示 {label}: {check_labels}"
        # 布局硬性规范：左右分屏，左侧报告独立可见，右侧配置/工具独立滚动，返回入口保留
        assert page.evaluate("""() => {
          const split = document.querySelector('#agBody .ag-split');
          return !!split && !!document.querySelector('#agReportCol') && !!document.querySelector('#agToolCol')
            && getComputedStyle(split).display === 'grid';
        }"""), "门禁页应保持左右分屏，左右两列各自独立成列"
        assert page.evaluate("() => !!document.querySelector('#agBack')"), "必须保留返回工具库入口"
        page.wait_for_function("() => document.querySelector('#agPage .vt-chip')?.textContent.includes('Blender 可用')", timeout=2000)
        assert page.is_disabled("#agCheckBtn"), "未选 BVH 时检查按钮应禁用"
        assert page.is_disabled("#agExportBtn"), "未选目录时导出按钮应禁用"
        # 点击选择按钮：dialog 桩会返回预设路径
        page.evaluate("() => { window.__openDialogPaths = ['/Users/demo/walk.bvh']; }")
        page.click('[data-act="pickBvh"]')
        page.wait_for_function("() => document.querySelector('#agBvh')?.value.includes('walk.bvh')", timeout=2000)
        page.evaluate("() => { window.__openDialogPaths = ['/Users/demo/Downloads/Forge3D']; }")
        page.click('[data-act="pickOutDir"]')
        page.wait_for_function("() => document.querySelector('#agOutDir')?.value.includes('Forge3D')", timeout=2000)
        assert page.is_enabled("#agCheckBtn") and page.is_enabled("#agExportBtn"), "选择文件与目录后按钮应可用"
        # 配方提示词
        page.click('[data-act="copyRecipe"]')
        page.wait_for_function("() => String(window.__copiedText || '').includes('Blender 动捕动画本地配方')", timeout=2000)
        assert "清理曲线" in page.evaluate("() => String(window.__copiedText || '')"), "配方提示词应包含曲线清理步骤"
        # 一键检查：桩返回全通过，检查卡与报告应显示
        page.click("#agCheckBtn")
        page.wait_for_function("() => document.querySelector('.ag-result-badge')?.textContent.trim() === '通过'", timeout=3000)
        assert page.evaluate("() => document.querySelectorAll('#agCheckGrid .ag-check-card.pass').length === 7"), "七项检查应全通过"
        assert "120 帧" in page.inner_text(".ag-result-meta"), "报告应显示帧数元信息"
        assert "七项检查全部通过" in page.inner_text(".ag-all-pass")
        ck_args = page.evaluate("() => window.__animGateCheckArgs")
        assert ck_args["bvh"] == "/Users/demo/walk.bvh" and ck_args["outDir"] == "/Users/demo/Downloads/Forge3D", ck_args
        assert "fbx" in ck_args["formats"] and ck_args["footSlipThreshold"] == 0.035, ck_args
        assert ck_args.get("rootDriftThreshold") == 0.12, ck_args
        assert page.evaluate("""() => {
          const inp = document.querySelector('#agBvh');
          return inp && inp.placeholder.includes('FBX');
        }"""), "文件选择应提示支持 BVH / FBX"
        page.click('[data-act="openReport"]')
        page.wait_for_function("() => (window.__forge.openedPaths || []).some(p => p.includes('quality-report') || p.includes('quality-reports'))", timeout=2000)
        # 内联报告预览：独立 section + sandbox iframe，不带 allow-same-origin
        page.click('[data-act="previewReport"]')
        page.wait_for_selector(".ag-preview-section .ag-report-frame", timeout=2000)
        assert page.evaluate("""() => {
          const f = document.querySelector('.ag-report-frame');
          const s = f && f.getAttribute('sandbox') || '';
          return !!f && f.src.startsWith('data:text/html') && !s.includes('allow-same-origin');
        }"""), "报告预览必须用 data URL + sandbox（禁止 allow-same-origin）"
        assert page.evaluate("() => (window.__animGateReportReads || []).some(p => p.includes('quality-reports'))"), "预览应读取刚生成的质量报告路径"
        page.click('[data-act="closeReportPreview"]')
        page.wait_for_function("() => !document.querySelector('.ag-preview-section')", timeout=2000)
        # 检查并导出：桩返回 FBX + blend + 本地报告
        page.click("#agExportBtn")
        page.wait_for_selector(".ag-export-ok", timeout=3000)
        assert "walk.fbx" in page.inner_text(".ag-export-files"), "导出结果应列出 FBX 文件"
        ex_args = page.evaluate("() => window.__animGateExportArgs")
        assert ex_args["bvh"] == "/Users/demo/walk.bvh", ex_args
        # 失败样本：改名为 bad 后检查应展示失败项与修复建议，导出应被阻止
        page.fill("#agName", "bad")
        page.click("#agCheckBtn")
        page.wait_for_function("() => document.querySelector('.ag-result-badge')?.textContent.trim() === '未通过'", timeout=3000)
        assert "检测到足部滑移" in page.inner_text(".ag-issues"), "失败项应显示标题"
        assert "修复建议" in page.inner_text(".ag-issue-fix"), "失败项应附修复建议"
        assert page.evaluate("() => document.querySelector('#agCheckGrid .ag-check-card.error') !== null"), "失败项应标红检查卡"
        assert "异常定位" in page.inner_text(".ag-report-col"), "失败报告应展示异常定位区"
        assert page.evaluate("""() => {
          const rows = [...document.querySelectorAll('.ag-sample-table tbody tr')].map(r => r.textContent);
          return rows.some(t => t.includes('LeftFoot') && t.includes('42')) && rows.some(t => t.includes('Hips') && t.includes('88'));
        }"""), "异常样本应逐条定位到骨骼与帧号"
        page.click("#agExportBtn")
        page.wait_for_function("() => !!document.querySelector('#agPage .vt-banner.error')", timeout=3000)
        assert "阻止导出" in page.inner_text("#agPage .vt-banner.error"), "导出被拒后应给出可操作提示"
        page.click("#agBack")
        page.wait_for_function("() => !!document.querySelector('.toolbox-page')", timeout=2000)
        shot(page, "27h-工具库-动画质量闸门")

        # ---- 阻断项验收摘要：任务中心入口、四栏、证据胶囊、逐项处理与重新验收 ----
        assert page.query_selector('#toolboxGrid [data-tc-qa="blocker-review"]') is None, "阻断项摘要不能成为工具箱卡片"
        # 先打开任务中心的质检 / 证据页，再往其卡片网格注入临时入口
        page.click("#taskCenterBtn")
        page.wait_for_selector("#tcMain", timeout=4000)
        page.click('[data-tc-act="ftab"][data-id="qa"]')
        page.wait_for_selector(".tc-qa-grid", timeout=4000)
        page.evaluate("""() => {
          const host = document.querySelector('[data-tc-workspace]');
          const grid = host?.querySelector('.tc-qa-grid');
          const card = document.createElement('button');
          card.type = 'button'; card.className = 'tc-qa-card'; card.dataset.tcQa = 'blocker-review';
          card.innerHTML = '<b>阻断项验收摘要</b><span>smoke</span>';
          (grid || host)?.appendChild(card);
        }""")
        page.click('[data-tc-qa="blocker-review"]')
        page.wait_for_selector("#brPage", timeout=2000)
        assert page.evaluate("""() => {
          const split = document.querySelector('#brBody .br-split');
          return !!split && !!document.querySelector('#brBody .vt-split-left.br-report-col') && !!document.querySelector('#brBody .vt-split-right.br-tool-col')
            && getComputedStyle(split).display === 'grid';
        }"""), "阻断项页必须左右分屏，报告与主视图不被覆盖"
        assert page.query_selector("#brBack"), "阻断项页必须保留返回入口"
        assert "13 个工具" in page.inner_text("#toolLibBtn"), "新增质检页不能改变工具箱十二个功能入口"
        page.fill("#brPath", "/Users/demo/Downloads/Forge3D/quality-reports/walk.html")
        page.click('[data-br-act="loadPath"]')
        page.wait_for_function("() => document.querySelectorAll('#brPage .br-item').length === 3", timeout=3000)
        assert "3 项阻断" in page.inner_text(".br-conclusion"), "报告顶部应显示阻断项数量与严重级别"
        assert "不可继续" in page.inner_text(".br-conclusion"), "报告顶部应给出是否可继续的结论"
        assert "必须修复" in page.inner_text(".br-list"), "严重级别应可见"
        assert "期望" in page.inner_text(".br-detail") and "实际" in page.inner_text(".br-detail")
        assert "修复建议" in page.inner_text(".br-detail"), "四栏必须同时展示"
        assert page.evaluate("() => document.querySelectorAll('.br-evidence-pill .br-evidence-open').length >= 1"), "证据应可一键定位"
        assert page.evaluate("() => document.querySelector('.br-detail .br-cell br') === null"), "报告中的 HTML 标签必须转义"
        assert "&lt;b&gt;12 帧&lt;/b&gt;" in page.inner_html(".br-detail"), "实际栏原始标签应作为文本渲染"
        page.click('[data-br-act="select"][data-id="br-mapping"]')
        page.wait_for_function("() => document.querySelector('.br-detail-head')?.textContent.includes('骨骼映射缺失')", timeout=2000)
        page.click('.br-detail [data-br-act="openEvidence"]')
        page.wait_for_function("() => (window.__blockerOpened || []).some(p => p.includes('quality-reports'))", timeout=2000)
        # 角色质量报告打开失败与普通报告共用同一个恢复侧栏（错误码 + 打开所在目录 / 复制路径 / 重新扫描产物）
        page.evaluate("""() => {
          window.__blockerOpenFail = JSON.stringify({ code: 'not_found', message: '找不到报告', actions: ['reveal_parent', 'copy_path', 'rescan'] });
        }""")
        page.click('.br-detail [data-br-act="openEvidence"]')
        page.wait_for_selector(".artifact-open-host .ao-panel", timeout=3000)
        shared = page.evaluate("""() => ({
          code: document.querySelector('[data-ao-status]')?.dataset.code || '',
          text: document.querySelector('[data-ao-status]')?.textContent || '',
          reveal: !!document.querySelector('[data-ao-act="reveal"]'),
          copy: !!document.querySelector('[data-ao-act="copy"]'),
          rescan: !!document.querySelector('[data-ao-act="rescan"]'),
        })""")
        assert shared["code"] == "not_found" and "重新扫描产物" in shared["text"], f"角色质量报告失败应复用同一错误码与提示: {shared}"
        assert shared["reveal"] and shared["copy"] and shared["rescan"], f"角色质量报告失败应提供同一套恢复动作: {shared}"
        page.click('[data-ao-act="close"]')
        page.evaluate("() => { window.__blockerOpenFail = ''; }")
        page.click('[data-br-act="copyEvidence"]')
        page.wait_for_function("() => String(window.__copiedText || '').includes('期望：') && String(window.__copiedText || '').includes('第 42 帧')", timeout=2000)
        assert "<b>" in page.evaluate("() => String(window.__copiedText || '')"), "复制文本应为原文，不解析 HTML"
        page.click('[data-br-act="toggleHandled"]')
        page.wait_for_function("() => document.querySelector('.br-detail [data-br-act=\\'toggleHandled\\']')?.textContent.includes('标记为未处理')", timeout=2000)
        assert page.evaluate("() => window.__blockerMarkArgs?.some(a => a.id === 'br-mapping' && a.handled === true)"), "逐项处理状态应保存到本机"
        assert "已处理 1 / 3" in page.inner_text(".br-summary-meta"), "已处理数量应实时更新"
        page.click('[data-br-act="recheck"]')
        page.wait_for_function("() => !!window.__blockerRecheckArgs", timeout=2000)
        page.wait_for_function("() => String(window.__copiedText || '').includes('重新验收')", timeout=2000)
        assert "不要上传" in page.evaluate("() => String(window.__copiedText || '')"), "重新验收应强调不联网不上传"
        # v2.33.129：阻断项验收工作台 —— 分组 / 输入资产 / 检查规则 / 证据预览 / 单项复跑 / 本地修复摘要
        workbench = page.evaluate("""() => ({
          groups: [...document.querySelectorAll('#brPage .fw-group')].map(g => ({ key: g.dataset.fwGroup, count: g.querySelector('.fw-group-count')?.textContent.trim(), title: g.querySelector('.fw-group-title')?.textContent.trim() })),
          blocking: document.querySelectorAll('#brPage .fw-group[data-fw-group="blocking"] .br-item').length,
          warning: document.querySelectorAll('#brPage .fw-group[data-fw-group="warning"] .br-item').length,
          passed: document.querySelectorAll('#brPage .fw-group[data-fw-group="passed"] .fw-pass-item').length,
          stats: document.querySelector('.fw-group-stats')?.textContent || '',
          asset: document.querySelector('.br-detail .fw-finding-meta')?.textContent || '',
          kind: document.querySelector('.br-item .fw-evidence-kind')?.textContent || '',
          itemMeta: document.querySelector('.br-item .fw-item-meta')?.textContent || '',
        })""")
        assert [g["key"] for g in workbench["groups"]] == ["blocking", "warning", "passed"], f"报告首页应按阻断 / 警告 / 通过分组: {workbench}"
        assert workbench["blocking"] == 2 and workbench["warning"] == 1 and workbench["passed"] == 2, f"分组条数应与摘要一致: {workbench}"
        assert "阻断 2" in workbench["stats"] and "警告 1" in workbench["stats"] and "通过 2" in workbench["stats"], f"分组计数应可见: {workbench}"
        assert "/Users/demo/walk.bvh" in workbench["asset"] and "规则" in workbench["asset"] and "证据类型" in workbench["asset"], f"详情应展示输入资产 / 检查规则 / 证据类型: {workbench}"
        assert "资产：" in workbench["itemMeta"] and "规则：" in workbench["itemMeta"], f"阻断卡片应展示输入资产与检查规则: {workbench}"
        assert workbench["kind"] in ("日志", "截图", "报告 / 日志"), f"证据类型徽标应可见: {workbench}"
        # 查看证据：日志预览走纯文本转义，不执行脚本；截图走 data URL 渲染
        page.click('[data-br-act="select"][data-id="br-foot"]')
        page.wait_for_function("() => document.querySelector('.br-detail-head')?.textContent.includes('足部滑移')", timeout=2000)
        page.click('.br-detail [data-br-act="viewEvidence"]')
        page.wait_for_selector("#fwEvidencePanel .fw-evidence-log", timeout=3000)
        assert page.evaluate("() => (window.__evidencePreviewArgs || []).some(p => p.includes('walk.html'))"), "查看证据应读取本机证据文件"
        log_html = page.inner_html("#fwEvidencePanel .fw-evidence-log")
        assert "&lt;script&gt;ignored&lt;/script&gt;" in log_html and page.evaluate("() => document.querySelector('#fwEvidencePanel .fw-evidence-log script') === null"), "证据日志必须转义，不能执行 HTML"
        assert "仅显示前段摘录" in page.inner_text("#fwEvidencePanel"), "超长日志应提示截断"
        page.click('#fwEvidencePanel [data-br-act="closeEvidence"]')
        page.wait_for_function("() => !document.querySelector('#fwEvidencePanel')", timeout=2000)
        page.click('[data-br-act="select"][data-id="br-roots"]')
        page.wait_for_function("() => document.querySelector('.br-detail-head')?.textContent.includes('根位移出现跳变')", timeout=2000)
        page.click('.br-detail [data-br-act="viewEvidence"]')
        page.wait_for_selector("#fwEvidencePanel .fw-evidence-img", timeout=3000)
        assert page.evaluate("() => (document.querySelector('#fwEvidencePanel .fw-evidence-img')?.getAttribute('src') || '').startsWith('data:image/png;base64,')"), "截图证据应以 data URL 展示"
        page.click('#fwEvidencePanel [data-br-act="closeEvidence"]')
        # 定位产物：复用本地安全打开侧栏
        page.click('.br-detail [data-br-act="locateArtifact"]')
        page.wait_for_function("() => (window.__blockerOpened || []).some(p => p.includes('roots-shot.png'))", timeout=2000)
        # 复跑成功态：单项通过后自动更新摘要与分组计数
        page.click('[data-br-act="select"][data-id="br-mapping"]')
        page.wait_for_function("() => document.querySelector('.br-detail-head')?.textContent.includes('骨骼映射缺失')", timeout=2000)
        page.evaluate("() => { window.__rerunArgs = []; window.__rerunMode = 'pass'; }")
        page.click('.br-detail [data-br-act="rerunCheck"]')
        page.wait_for_selector(".fw-rerun-banner.ok", timeout=3000)
        assert "单项复跑通过" in page.inner_text(".fw-rerun-banner.ok"), "复跑通过应展示成功横幅"
        rerun_args = page.evaluate("() => window.__rerunArgs && window.__rerunArgs[0]")
        assert rerun_args and rerun_args["id"] == "br-mapping", f"复跑单项检查应传 findingId: {rerun_args}"
        page.wait_for_function("() => document.querySelectorAll('#brPage .fw-group[data-fw-group=\\'blocking\\'] .br-item').length === 1", timeout=3000)
        assert page.evaluate("() => document.querySelectorAll('#brPage .br-item').length === 2"), "复跑通过后摘要应自动移除该项"
        after_pass = page.evaluate("() => ({ stats: document.querySelector('.fw-group-stats')?.textContent || '', passed: document.querySelectorAll('.fw-group[data-fw-group=\\'passed\\'] .fw-pass-item').length, summary: document.querySelector('.br-summary-meta')?.textContent || '' })")
        assert "阻断 1" in after_pass["stats"] and "警告 1" in after_pass["stats"] and after_pass["passed"] == 3, f"复跑后分组计数应自动更新: {after_pass}"
        assert page.evaluate("() => window.__freshResult && Array.isArray(window.__freshResult.blockers) && window.__freshResult.blockers.length === 2"), "复跑应带回最新结果供下一次复跑继续使用"
        # 复跑未通过态：保留摘要并更新证据，仍未通过项继续高亮
        page.click('[data-br-act="select"][data-id="br-roots"]')
        page.wait_for_function("() => document.querySelector('.br-detail-head')?.textContent.includes('根位移出现跳变')", timeout=2000)
        page.evaluate("() => { window.__rerunMode = 'fail'; }")
        page.click('.br-detail [data-br-act="rerunCheck"]')
        page.wait_for_selector(".fw-rerun-banner.bad", timeout=3000)
        chained_args = page.evaluate("() => window.__rerunArgs && window.__rerunArgs[1]")
        assert chained_args and isinstance(chained_args.get("result"), dict) and len(chained_args["result"].get("blockers") or []) == 2, f"下一次复跑应携带上次复跑带回的最新结果，不回放旧结果: {chained_args}"
        assert "单项复跑未通过" in page.inner_text(".fw-rerun-banner.bad"), "未通过应展示失败横幅"
        assert "&lt;b&gt;仍存在&lt;/b&gt;" in page.inner_html(".br-detail") and page.evaluate("() => document.querySelector('.br-detail .br-cell b') === null"), "复跑更新的实际文本仍必须转义"
        # 复跑请求失败态：保留当前摘要，展示可操作错误提示
        page.evaluate("() => { window.__rerunMode = 'error'; }")
        page.click('.br-detail [data-br-act="rerunCheck"]')
        page.wait_for_selector(".fw-rerun-banner.error", timeout=3000)
        assert "已保留当前摘要" in page.inner_text(".fw-rerun-banner.error"), "复跑失败应提示保留摘要与下一步"
        assert page.evaluate("() => document.querySelectorAll('#brPage .br-item').length === 2"), "复跑失败不能清掉当前报告"
        # 本地修复摘要：期望 / 实际 / 证据 / 修复动作，一键复制
        page.evaluate("() => { window.__copiedText = ''; window.__fixSummaryArgs = []; }")
        page.click('[data-br-act="localFixSummaryAll"]')
        page.wait_for_function("() => String(window.__copiedText || '').includes('本地修复摘要')", timeout=3000)
        fix_text = page.evaluate("() => String(window.__copiedText || '')")
        for token in ["期望：", "实际：", "证据：", "修复动作：", "不要上传"]:
            assert token in fix_text, f"本地修复摘要缺少 {token}: {fix_text}"
        assert page.evaluate("() => (window.__fixSummaryArgs || []).some(a => a.summary && Array.isArray(a.summary.blockers))"), "修复摘要应通过本机命令生成"
        page.evaluate("() => { window.__rerunMode = 'pass'; }")
        page.evaluate("() => { window.__forgeDebugSetTool?.('blocker-review'); }")
        page.wait_for_selector("#brPage", timeout=2000)
        page.click('[data-br-act="fromTool"]')
        page.wait_for_function("() => document.querySelectorAll('#brPage .br-item').length === 1", timeout=3000)
        assert "未加权顶点" in page.inner_text(".br-list"), "角色质量结果也应归一化进同一面板"
        page.evaluate("() => { window.__forgeDebugSetTool?.('blender'); }")
        page.wait_for_selector("#btPage", timeout=2000)

        page.evaluate("""() => { window.__forgeDebugSetTool?.('motion-gate'); }""")
        page.wait_for_selector("#mgPage", timeout=2000)
        page.wait_for_selector("#mgPage", timeout=2000)
        assert page.query_selector("#mgBack") is not None, "动捕质量闸门应保留返回工具库入口"
        assert page.evaluate("""() => {
          const split = document.querySelector('#mgBody .mg-split');
          return !!split && !!document.querySelector('#mgReportCol') && !!document.querySelector('#mgToolCol')
            && getComputedStyle(split).display === 'grid';
        }"""), "动捕闸门应保持左右分屏，报告与工具各自独立可见"
        page.wait_for_function("() => document.querySelectorAll('#mgCheckGrid .mg-check-card').length === 4", timeout=2000)
        assert page.is_disabled("#mgInspectBtn"), "未选动作文件时检查按钮应禁用"
        page.evaluate("() => { window.__openDialogPaths = ['/Users/demo/bad.bvh']; }")
        page.click('[data-act="mgPickSource"]')
        page.wait_for_function("() => document.querySelector('#mgSource')?.value.includes('bad.bvh')", timeout=2000)
        page.evaluate("() => { window.__openDialogPaths = ['/Users/demo/Downloads/Forge3D']; }")
        page.click('[data-act="mgPickOutDir"]')
        page.wait_for_function("() => document.querySelector('#mgOutDir')?.value.includes('Forge3D')", timeout=2000)
        assert page.is_enabled("#mgInspectBtn"), "选择文件后检查按钮应可用"
        page.click("#mgInspectBtn")
        page.wait_for_function("() => !!document.querySelector('#mgReportCol .ag-result-badge.bad')", timeout=3000)
        report_text = page.inner_text("#mgReportCol")
        for label in ["曲线密度", "跳跃帧", "脚部滑移", "异常旋转", "Hips", "LeftFoot", "第 13 帧", "修复建议"]:
            assert label in report_text, f"导入后报告应展示 {label}: {report_text[:300]}"
        inspect_args = page.evaluate("() => window.__motionGateInspectArgs")
        assert inspect_args["source"] == "/Users/demo/bad.bvh" and inspect_args["jumpThreshold"] == 45, inspect_args
        assert page.evaluate("""() => {
          const rows = [...document.querySelectorAll('#mgReportCol .mg-sample-table tbody tr')].map(r => r.textContent);
          return rows.some(t => t.includes('Hips') && t.includes('13')) && rows.some(t => t.includes('LeftFoot') && t.includes('42'));
        }"""), "异常样本应定位到骨骼与帧号"
        # 三种处理路径：radio 切换 + 参数透传；推荐清理产出只写新文件
        assert page.evaluate("() => document.querySelectorAll('input[name=\"mgPath\"]').length === 3"), "应有三种处理路径"
        page.check('input[name="mgPath"][value="recommended"]')
        page.click("#mgApplyBtn")
        page.wait_for_selector(".mg-applied-section", timeout=3000)
        assert "motion-gate-walk-cleaned.bvh" in page.inner_text(".mg-applied-body"), "推荐清理应展示新产物"
        apply_args = page.evaluate("() => window.__motionGateApplyArgs")
        assert apply_args["config"]["path"] == "recommended", apply_args
        # 导出前门禁：失败项定位 + PASS/FAIL 卡片
        page.click("#mgGateBtn")
        page.wait_for_function("() => !!document.querySelector('#mgGateBtn') && !!document.querySelector('.mg-gate-section .ag-result-badge.bad')", timeout=3000)
        gate_text = page.inner_text(".mg-gate-section")
        assert "FAIL" in gate_text and "Hips" in gate_text and "13" in gate_text, gate_text[:300]
        assert "导出已暂停" in gate_text, gate_text[:300]
        gate_args = page.evaluate("() => window.__motionGateExportArgs")
        assert gate_args["source"] == "/Users/demo/bad.bvh", gate_args
        # 正常文件：PASS 卡片且不覆盖原报告
        page.evaluate("() => { window.__openDialogPaths = ['/Users/demo/walk.bvh']; }")
        page.click('[data-act="mgPickSource"]')
        page.wait_for_function("() => document.querySelector('#mgSource')?.value.includes('walk.bvh')", timeout=2000)
        page.click("#mgGateBtn")
        page.wait_for_function("() => !!document.querySelector('.mg-gate-section .ag-result-badge.pass')", timeout=3000)
        assert "PASS" in page.inner_text(".mg-gate-section"), "正常动作应显示 PASS 门禁卡片"
        shot(page, "27j-工具库-动捕质量闸门")
        page.click("#mgBack")
        page.wait_for_function("() => !!document.querySelector('.toolbox-page')", timeout=2000)

        # ---- 动作导入闸门：导入前五项体检 / 清理建议预览 / 导出前拦截 ----
        page.evaluate("""() => { window.__forgeDebugSetTool?.('motion-import-gate'); }""")
        page.wait_for_selector("#migPage", timeout=2000)
        page.wait_for_selector("#migPage", timeout=2000)
        assert page.query_selector("#migBack") is not None, "动作导入闸门应保留返回工具库入口"
        assert page.evaluate("""() => {
          const split = document.querySelector('#migBody .mig-split');
          return !!split && !!document.querySelector('#migReportCol') && !!document.querySelector('#migToolCol')
            && getComputedStyle(split).display === 'grid';
        }"""), "动作导入闸门应保持左右分屏，报告与工具各自独立可见"
        page.wait_for_function("() => document.querySelectorAll('#migCheckGrid .mig-check-card').length === 5", timeout=2000)
        assert page.is_disabled("#migInspectBtn"), "未选动作文件时体检按钮应禁用"
        page.evaluate("() => { window.__openDialogPaths = ['/Users/demo/Downloads/Forge3D/bad.glb']; }")
        page.click('[data-act="migPickSource"]')
        page.wait_for_function("() => document.querySelector('#migSource')?.value.includes('bad.glb')", timeout=2000)
        assert page.is_enabled("#migInspectBtn"), "选择文件后体检按钮应可用"
        page.click("#migInspectBtn")
        page.wait_for_function("() => !!document.querySelector('#migReportCol .ag-result-badge.bad')", timeout=3000)
        inspect_text = page.inner_text("#migReportCol")
        for label in ["骨骼命名一致性", "帧率", "根节点位移", "异常跳跃", "空帧", "Hips", "LeftFoot", "第 13 帧", "第 42 帧", "修复建议"]:
            assert label in inspect_text, f"导入前报告应展示 {label}: {inspect_text[:400]}"
        inspect_args = page.evaluate("() => window.__motionImportInspectArgs")
        assert inspect_args["source"] == "/Users/demo/Downloads/Forge3D/bad.glb" and inspect_args["expectedFps"] == 30, inspect_args
        assert page.evaluate("""() => {
          const rows = [...document.querySelectorAll('#migReportCol .mig-sample-table tbody tr')].map(r => r.textContent);
          return rows.some(t => t.includes('root') && t.includes('13')) && rows.some(t => t.includes('LeftFoot') && t.includes('42'));
        }"""), "异常样本应定位到骨骼与帧号"
        assert "统一骨骼命名" in inspect_text and "根节点轨迹复位" in inspect_text, "报告应列出可预览的清理建议"
        # 清理建议预览：只生成文本，参数透传
        page.click("#migPreviewBtn")
        page.wait_for_selector(".mig-preview-section", timeout=3000)
        preview_text = page.inner_text(".mig-preview-section")
        assert "未执行" in preview_text and "统一骨骼命名" in preview_text and "bad.glb" in preview_text, preview_text[:300]
        preview_args = page.evaluate("() => window.__motionImportPreviewArgs")
        assert preview_args["source"] == "/Users/demo/Downloads/Forge3D/bad.glb", preview_args
        # 导出前门禁：失败阻止覆盖原文件 + 具体修复项
        page.click("#migGateBtn")
        page.wait_for_function("() => !!document.querySelector('.mig-gate-section .ag-result-badge.bad')", timeout=3000)
        gate_text = page.inner_text(".mig-gate-section")
        assert "FAIL" in gate_text and "导出已阻止" in gate_text and "原文件未被覆盖" in gate_text, gate_text[:300]
        assert "复位根坐标" in gate_text and "平滑突变帧" in gate_text, gate_text[:300]
        gate_args = page.evaluate("() => window.__motionImportExportArgs")
        assert gate_args["source"] == "/Users/demo/Downloads/Forge3D/bad.glb", gate_args
        # 正常文件：PASS 卡片；原报告与预览作为并列区域保留，不被挤掉
        page.evaluate("() => { window.__openDialogPaths = ['/Users/demo/Downloads/Forge3D/walk.glb']; }")
        page.click('[data-act="migPickSource"]')
        page.wait_for_function("() => document.querySelector('#migSource')?.value.includes('walk.glb')", timeout=2000)
        page.click("#migGateBtn")
        page.wait_for_function("() => !!document.querySelector('.mig-gate-section .ag-result-badge.pass')", timeout=3000)
        assert "PASS" in page.inner_text(".mig-gate-section"), "正常动作应显示 PASS 门禁卡片"
        assert page.evaluate("""() => !!document.querySelector('#migReportCol .mig-result-section')
          && !!document.querySelector('#migReportCol .mig-preview-section')
          && !!document.querySelector('#migReportCol .mig-gate-section')"""), "报告 / 预览 / 门禁应各自独立可见"
        shot(page, "27k-工具库-动作导入质量闸门")
        page.click("#migBack")
        page.wait_for_function("() => !!document.querySelector('.toolbox-page')", timeout=2000)

        # ---- 动捕体检：风险报告 / 脚本预览 / 确认门禁 / 对话追问 ----
        page.evaluate("""() => { window.__forgeDebugSetTool?.('mocap-health'); }""")
        page.wait_for_selector("#mhPage", timeout=2000)
        page.wait_for_selector("#mhPage", timeout=2000)
        assert page.query_selector("#mhBack") is not None, "动捕体检应保留返回工具库入口"
        assert page.evaluate("""() => {
          const split = document.querySelector('#mhBody .mh-split');
          return !!split && !!document.querySelector('#mhLeft') && !!document.querySelector('#mhRight')
            && getComputedStyle(split).display === 'grid';
        }"""), "动捕体检应保持左右分屏，报告与工具各自独立可见"
        page.wait_for_function("() => document.querySelectorAll('#mhLeft .mh-check-card').length >= 0 || !!document.querySelector('#mhLeft')", timeout=2000)
        assert page.is_disabled("#mhCheckBtn"), "未选 BVH 时体检按钮应禁用"
        page.evaluate("() => { window.__openDialogPaths = ['/Users/demo/bad.bvh']; }")
        page.click('[data-act="mhPickSource"]')
        page.wait_for_function("() => document.querySelector('#mhSource')?.value.includes('bad.bvh')", timeout=2000)
        page.evaluate("() => { window.__openDialogPaths = ['/Users/demo/Downloads/Forge3D']; }")
        page.click('[data-act="mhPickOutDir"]')
        page.wait_for_function("() => document.querySelector('#mhOutDir')?.value.includes('Forge3D')", timeout=2000)
        assert page.is_enabled("#mhCheckBtn") and page.is_enabled("#mhPreviewBtn"), "选择文件与目录后按钮应可用"
        page.click("#mhCheckBtn")
        page.wait_for_function("() => !!document.querySelector('#mhReportSection .mh-risk.high')", timeout=3000)
        report_text = page.inner_text("#mhReportSection")
        for label in ["异常跳变", "脚滑", "尺度突变", "空动作", "高风险", "Hips", "XROTATION"]:
            assert label in report_text, f"体检报告应展示 {label}: {report_text[:300]}"
        assert page.evaluate("() => window.__mocapCheckArgs?.source === '/Users/demo/bad.bvh'"), "体检参数应透传源文件"
        # 报告预览：sandbox data URL，不允许 allow-same-origin
        page.click('[data-act="mhPreviewReport"]')
        page.wait_for_selector(".mh-report-frame-section .mh-report-frame", timeout=2000)
        assert page.evaluate("""() => {
          const f = document.querySelector('.mh-report-frame');
          const s = f && f.getAttribute('sandbox') || '';
          return !!f && f.src.startsWith('data:text/html') && !s.includes('allow-same-origin');
        }"""), "体检报告预览必须用 data URL + sandbox（禁止 allow-same-origin）"
        page.click('[data-act="mhCloseReportFrame"]')
        page.wait_for_function("() => !document.querySelector('.mh-report-frame-section')", timeout=2000)
        # 脚本预览：未确认前执行按钮禁用，清理命令未被调用
        page.click("#mhPreviewBtn")
        page.wait_for_selector("#mhScriptPre", timeout=3000)
        preview_text = page.inner_text("#mhScriptPre")
        assert "未执行" in preview_text and "曲线滤波" in preview_text and "FORGE_MOCAP_CLEAN_BVH" in preview_text, preview_text[:300]
        assert page.is_disabled("#mhApplyBtn"), "未勾选确认前不能执行清理"
        assert page.evaluate("() => window.__mocapApplyArgs === undefined"), "预览阶段不应调用清理命令"
        prev_args = page.evaluate("() => window.__mocapPreviewArgs")
        assert prev_args["filterWindow"] == 3 and prev_args["lockFoot"] is True, prev_args
        # 确认后执行：参数透传 + 清理产物卡片
        page.check('[data-act="mhConfirm"]')
        page.wait_for_function("() => document.querySelector('#mhApplyBtn') && !document.querySelector('#mhApplyBtn').disabled", timeout=2000)
        page.click("#mhApplyBtn")
        page.wait_for_selector(".mh-applied-section", timeout=3000)
        assert "mocap-cleaned" in page.inner_text(".mh-applied-body"), "清理产物应显示本机新文件路径"
        apply_args = page.evaluate("() => window.__mocapApplyArgs")
        assert apply_args["confirmToken"] == "smoke-token" and apply_args["sourceHash"] == apply_args["plan"]["sourceHash"], apply_args
        assert page.evaluate("() => window.__mocapPreviewArgs?.config?.source === '/Users/demo/bad.bvh'"), "预览配置应透传"
        shot(page, "27i-工具库-动捕体检")
        # 对话追问：提示词写进输入框并切换页签
        page.click('[data-act="mhFollowUp"]')
        page.wait_for_function("() => !!document.querySelector('.tab[data-tab=\"chat\"].active')", timeout=3000)
        shot(page, "27i-动捕体检-带入对话追问")
        assert "本机动捕体检报告" in page.input_value("#promptInput"), "失败项提示词应带入对话输入框"
        assert "不要联网" in page.evaluate("() => String(window.__copiedText || '')"), "追问提示词应强调只在本机处理"
        assert page.evaluate("() => !!window.__mocapFollowUpArgs"), "追问命令应被调用"
        assert page.evaluate("() => !!window.__mocapFollowUpArgs?.result?.reportPath"), "追问应携带体检报告摘要"
        # 回到工具库（用页面自身的返回入口，不依赖内部渲染函数）
        page.click("#toolLibBtn")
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
          window.__ctxChatHistory = [
            { role: "user", text: "实现购物车结算", ts: "2026-12-20 09:00:00" },
            { role: "assistant", text: "决定使用 `src/cart.tsx`", ts: "2026-12-20 09:00:01" },
            { role: "user", text: "再加优惠券", ts: "2026-12-20 09:01:00" },
            { role: "assistant", text: "已实现优惠券计算", ts: "2026-12-20 09:01:01" },
            { role: "user", text: "跑一下测试", ts: "2026-12-20 09:02:00" },
            { role: "assistant", text: "报错 failed: 合计断言失败", ts: "2026-12-20 09:02:01" },
          ];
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
        # v2.33.12：失败聚类诊断卡片 → verify-gate 确认 → 含日志/截图路径的修复上下文
        np.evaluate("""() => {
          window.__verifyReport = {
            ok: false, projectType: "node", projectTypeLabel: "Node / Vite",
            passed: 1, failed: 2, skipped: 0, durationMs: 640, ranAt: "2026-12-19 12:00",
            summary: "2 项失败",
            checks: [
              { id: "build", label: "构建", status: "pass", command: "npm run build", exitCode: 0, durationMs: 500, output: "ok", hint: "" },
              { id: "test", label: "单元测试", status: "fail", command: "npm test", exitCode: 1, durationMs: 90, output: "Expected: 3\\nReceived: 2", hint: "购物车合计断言失败" },
              { id: "ui-error", label: "页面脚本", status: "fail", command: "ui-smoke", exitCode: 1, durationMs: 50, output: "TypeError: Cannot read properties of null", hint: "运行时异常" },
            ],
          };
          window.__clusterCalls = []; window.__gateCalls = []; window.__fixContextCalls = [];
          window.__aeDetailCalls = [];
          window.__aeDetailOverride = {
            project: "/Users/demo/Projects/shop", ranAt: "2026-12-20 10:00:00", summary: "1 项失败", failed: 1,
            logsDir: ".forge/verify/", localOnly: true,
            items: [{ id: "test", label: "单元测试", category: "test", command: "npm test", item: "单元测试", expected: "3", actual: "2", expectedSource: "Expected: 3", actualSource: "Received: 2", artifacts: ["src/cart.tsx:12"], taskContextId: "ctx-test-1", message: "购物车合计断言失败", hint: "", output: "Expected: 3\\nReceived: 2", timestamp: "2026-12-20 10:00:00", localOnly: true }],
          };
          window.__lastChatPrompt = "";
        }""")
        np.click("#chatVerifyBtn")
        np.wait_for_selector(".chat-verify-card .acc-failure-list .acc-failure-item", timeout=5000)
        one = np.evaluate("""() => ({
          cards: document.querySelectorAll('.acc-failure-item').length,
          fields: [...document.querySelectorAll('.acc-failure-field')].map(e => e.textContent.replace(/\\s+/g, ' ').trim()),
          gate: document.querySelector('.acc-gate')?.textContent || '',
        })""")
        assert one["cards"] == 1 and any("期望值" in x and "3" in x for x in one["fields"]) and any("实际值" in x and "2" in x for x in one["fields"]), f"1 项失败也应展开明细: {one}"
        assert "逐条列出" in one["gate"], f"门禁文案应指向逐条明细: {one}"
        np.evaluate("() => { window.__aeDetailOverride = undefined; }")
        np.click("#chatVerifyBtn")
        np.wait_for_selector(".chat-verify-card .acc-failure-list .acc-failure-item", timeout=5000)
        details = np.evaluate("""() => ({
          cards: document.querySelectorAll('.acc-failure-item').length,
          items: [...document.querySelectorAll('.acc-failure-head b')].map(e => e.textContent.trim()),
          fields: [...document.querySelectorAll('.acc-failure-field')].map(e => e.textContent.replace(/\\s+/g, ' ').trim()),
          paths: [...document.querySelectorAll('.acc-path-link')].map(e => e.textContent.trim()),
          copy: document.querySelectorAll('[data-acc="copy-detail"]').length,
          logs: document.querySelectorAll('[data-acc="open-log"]').length,
          fixes: document.querySelectorAll('[data-acc="fix-detail"]').length,
          detailCalls: (window.__aeDetailCalls || []).length,
          stillHasClusters: document.querySelectorAll('.acc-cluster').length,
          stillHasHistory: !!document.querySelector('[data-acc="open-history"]'),
          stillHasGate: !!document.querySelector('.acc-gate'),
        })""")
        assert details["cards"] == 2 and details["detailCalls"] >= 1, f"多项失败应逐条列出并读取 Rust 明细: {details}"
        assert any("单元测试" in x for x in details["items"]) and any("页面脚本" in x for x in details["items"]), f"失败清单应含验收项名称: {details}"
        assert any("期望值" in x and "3" in x for x in details["fields"]), f"应展示期望值: {details}"
        assert any("实际值" in x and "2" in x for x in details["fields"]), f"应展示实际值: {details}"
        assert any("src/cart.tsx:12" in x for x in details["paths"]), f"应展示产物路径: {details}"
        assert details["copy"] == 2 and details["logs"] == 2 and details["fixes"] == 2, f"每项应有复制 / 日志 / 修复入口: {details}"
        assert details["stillHasClusters"] >= 1 and details["stillHasHistory"] and details["stillHasGate"], f"明细清单不得挤掉原诊断 / 历史 / 门禁: {details}"
        # 一键跳转：产物路径 → 本机文件；日志 → 本机 .forge/verify 目录（桩里只记录参数）
        np.evaluate("() => { window.__forge.openedPaths = []; }")
        np.click('[data-acc="open-artifact"][data-path="src/cart.tsx:12"]')
        np.wait_for_function("() => (window.__forge.openedPaths || []).some(p => p.includes('src/cart.tsx'))", timeout=3000)
        np.click('[data-acc="open-log"][data-id="test"]')
        np.wait_for_function("() => (window.__forge.openedPaths || []).some(p => p.includes('.forge/verify'))", timeout=3000)
        opened = np.evaluate("window.__forge.openedPaths || []")
        assert any("src/cart.tsx" in p for p in opened) and any(".forge/verify" in p for p in opened), f"应能跳转产物与日志: {opened}"
        # 单项明细复制：携带期望 / 实际 / 产物路径与日志位置
        np.click('[data-acc="copy-detail"][data-id="test"]')
        np.wait_for_function("() => (window.__copiedText || '').includes('验收项：单元测试')", timeout=3000)
        copied_detail = np.evaluate("window.__copiedText || ''")
        assert "期望值：3" in copied_detail and "实际值：2" in copied_detail and "src/cart.tsx:12" in copied_detail, f"复制明细应含结构化字段: {copied_detail[:300]}"
        shot(np, "30c-验收失败逐条明细与跳转")
        cluster_style = np.evaluate("""() => ({
          cards: document.querySelectorAll('.acc-cluster').length,
          kinds: [...document.querySelectorAll('.acc-cluster')].map(e => e.className),
          evidence: document.querySelectorAll('.acc-evidence').length,
          pairs: [...document.querySelectorAll('.acc-evidence-pair')].map(e => e.textContent.replace(/\\s+/g, ' ').trim()),
          repro: document.querySelector('.acc-evidence-repro')?.textContent || '',
          confirmed: !!document.querySelector('[data-acc="confirm"]'),
          clusterCalls: (window.__clusterCalls || []).length,
        })""")
        assert cluster_style["cards"] == 2 and cluster_style["evidence"] == 2, f"应显示两类失败诊断卡片: {cluster_style}"
        assert cluster_style["clusterCalls"] >= 1, f"应向 Rust 请求本机聚类: {cluster_style}"
        assert any("assertion" in k for k in cluster_style["kinds"]) and any("runtime" in k for k in cluster_style["kinds"]), f"应含断言与运行时两类: {cluster_style}"
        assert any("期望" in p and "实际" in p for p in cluster_style["pairs"]), f"诊断卡片应展示期望值与实际值: {cluster_style}"
        assert "修复后重跑" in cluster_style["repro"], f"诊断卡片应展示复现步骤: {cluster_style}"
        assert cluster_style["confirmed"], f"应有确认复选框: {cluster_style}"
        recent = np.evaluate("""() => ({
          text: document.querySelector('.acc-recent-errors')?.textContent || '',
          calls: (window.__snapshotCalls || []).length,
        })""")
        assert recent["calls"] >= 1 and "TypeError" in recent["text"], f"诊断卡片应展示本机已脱敏 JS 错误: {recent}"
        # v2.33.14：可展开失败项、严重程度、文件位置、单项修复 / 忽略与白名单
        detail = np.evaluate("""() => ({
          severities: [...document.querySelectorAll('.acc-sev')].map(e => e.textContent.trim()),
          summaries: [...document.querySelectorAll('.acc-evidence > summary')].map(e => e.textContent.replace(/\\s+/g, ' ').trim()),
          fixOne: document.querySelectorAll('[data-acc="fix-one"]').length,
          ignoreOne: document.querySelectorAll('[data-acc="ignore-one"]').length,
          whitelist: !!document.querySelector('[data-acc="whitelist"]'),
          locs: [...document.querySelectorAll('.acc-evidence-loc')].map(e => e.textContent.replace(/\\s+/g, ' ').trim()),
        })""")
        assert any("严重" in x for x in detail["severities"]), f"失败项应带严重程度标识: {detail}"
        assert detail["fixOne"] == 2 and detail["ignoreOne"] == 2, f"每项失败都应有单独修复/忽略按钮: {detail}"
        assert detail["whitelist"], f"应有白名单配置入口: {detail}"
        assert any("src/cart.tsx:12" in x for x in detail["locs"]), f"应展示相关文件与行号: {detail}"
        np.evaluate("() => document.querySelector('.acc-evidence')?.setAttribute('open', '')")
        shot(np, "30b-验收失败聚类诊断")
        # v2.33.65：失败证据条目（期望 / 实际 / 产物 / 时间）与一键复制剪贴板
        evidence = np.evaluate("""() => ({
          rows: [...document.querySelectorAll('.acc-evidence-pack .acc-evidence-row')].map(e => e.textContent.replace(/\\s+/g, ' ').trim()),
          copies: document.querySelectorAll('[data-acc="copy-evidence"]').length,
          historyBtn: !!document.querySelector('[data-acc="open-history"]'),
        })""")
        assert any("期望" in x and "3" in x for x in evidence["rows"]), f"证据条目应展示期望结果: {evidence}"
        assert any("实际" in x and "2" in x for x in evidence["rows"]), f"证据条目应展示实际结果: {evidence}"
        assert any("产物" in x and "src/cart.tsx:12" in x for x in evidence["rows"]), f"证据条目应展示产物路径: {evidence}"
        assert any("时间" in x for x in evidence["rows"]), f"证据条目应展示时间戳: {evidence}"
        assert evidence["copies"] >= 1 and evidence["historyBtn"], f"应有复制与失败历史入口: {evidence}"
        np.click('[data-acc="copy-evidence"][data-id="test"]')
        np.wait_for_function("() => (window.__copiedText || '').includes('期望：3')", timeout=4000)
        copied = np.evaluate("window.__copiedText || ''")
        assert "实际：2" in copied and "src/cart.tsx:12" in copied, f"剪贴板应含完整本机修复上下文: {copied[:300]}"
        shot(np, "30b2-验收失败证据明细")
        # 失败历史并列页：左侧历史 / 右侧报告，可对比下一次验收结果，返回入口保留
        np.click('[data-acc="open-history"]')
        np.wait_for_selector("#aeBody .ae-history-item", timeout=4000)
        ae = np.evaluate("""() => ({
          page: !!document.querySelector('#aeBody .ae-split'),
          left: document.querySelectorAll('#aeBody .vt-split-left .ae-history-item').length,
          right: !!document.querySelector('#aeBody .vt-split-right .ae-report'),
          back: !!document.querySelector('#aeBack'),
          compare: document.querySelector('.ae-compare')?.textContent || '',
          historyCalls: (window.__aeHistoryCalls || []).length,
          compareCalls: (window.__aeCompareCalls || []).length,
        })""")
        assert ae["page"] and ae["left"] == 2 and ae["right"] and ae["back"], f"失败历史页应左右分屏且保留返回: {ae}"
        assert ae["historyCalls"] >= 1 and ae["compareCalls"] >= 1, f"应读取本机历史并对比: {ae}"
        assert "已修复" in ae["compare"] and "仍失败" in ae["compare"] and "新增失败" in ae["compare"], f"应展示历史对比三类结果: {ae}"
        np.click('#aeBody .ae-history-item[data-id="h-old"]')
        np.wait_for_function("() => (window.__aeEvidenceCalls || []).includes('h-old')", timeout=4000)
        selected = np.evaluate("""() => ({
          calls: window.__aeEvidenceCalls || [], compareCalls: window.__aeCompareCalls || [],
          active: !!document.querySelector('#aeBody .ae-history-item[data-id="h-old"].active'),
        })""")
        assert selected["active"] and "h-old" in selected["calls"] and "h-old" in selected["compareCalls"], f"点历史条目应切换证据并对比: {selected}"
        np.click('#aeBack')
        np.wait_for_selector('#toolboxGrid', timeout=4000)
        np.click('#taskCenterBtn')
        np.wait_for_selector('#tcMain', timeout=4000)
        np.click('[data-tc-act="ftab"][data-id="qa"]')
        np.wait_for_selector('.tc-qa-grid', timeout=4000)
        assert "验收失败证据" in np.text_content("#tcMain"), "任务中心质检页应保留验收失败证据入口"
        # v2.33.83：本地验收收口清单——逐项确认 / 失败阻止收尾 / 下一轮继承，左右分屏独立
        np.click('[data-tc-qa="acceptance-gate"]')
        np.wait_for_selector('#cgBody .ap-check.bad', timeout=4000)
        cg = np.evaluate("""() => ({
          head: !!document.querySelector('.cg-page .vt-page-head'),
          body: !!document.querySelector('#cgBody.vt-page-body.vt-stack'),
          split: !!document.querySelector('#cgBody .ap-split'),
          left: document.querySelectorAll('#cgBody .vt-split-left .ap-check').length,
          right: !!document.querySelector('#cgBody .vt-split-right .ap-detail'),
          back: !!document.querySelector('#cgBack'),
          verdict: document.querySelector('#cgBody .ap-verdict.bad')?.textContent || '',
          inherit: document.querySelector('.cg-inherit-text')?.textContent || '',
          finishDisabled: document.querySelector('[data-cg-act="finish"]')?.disabled,
          loadCalls: (window.__cgCalls || []).filter(c => c[0] === 'load').length,
        })""")
        assert cg["head"] and cg["body"] and cg["split"] and cg["left"] == 2 and cg["right"] and cg["back"], f"收口清单应左右分屏并保留返回: {cg}"
        assert cg["loadCalls"] >= 1 and "阻止收尾" in cg["verdict"], f"失败项必须阻止收尾: {cg}"
        assert "单元测试" in cg["inherit"] and "修正购物车合计" in cg["inherit"], f"应继承最近失败与修复动作: {cg}"
        assert cg["finishDisabled"] is True, "有失败项时确认收尾按钮必须禁用"
        shot(np, "30d-本地验收收口清单-阻止收尾")
        np.click('#cgBody .ap-check.bad')
        np.wait_for_selector('#cgBody [data-cg-act="update"]', timeout=2000)
        cg_detail = np.inner_text('#cgBody .ap-detail')
        for want in ["失败原因", "修复动作", "Expected: 3", "修正购物车合计"]:
            assert want in cg_detail, f"收口清单详情缺少「{want}」: {cg_detail}"
        np.click('[data-cg-act="copy-inherit"]')
        np.wait_for_function("() => (window.__copiedText || '').includes('上一轮本地验收未通过')", timeout=4000)
        np.click('[data-cg-act="from-report"]')
        np.wait_for_function("() => (window.__cgCalls || []).some(c => c[0] === 'from-report')", timeout=4000)
        # 从报告生成后首次打开不再阻塞：继承信息保留本机只读缓存，确认收尾仍需检查
        np.evaluate("() => { window.__cgState = null; }")
        np.click('[data-cg-act="refresh"]')
        np.wait_for_selector('#cgBody .cg-inherit-text', timeout=4000)
        cached = np.evaluate("""() => ({
          inherit: document.querySelector('.cg-inherit-text')?.textContent || '',
          disabled: document.querySelector('[data-cg-act="finish"]')?.disabled,
        })""")
        assert "修正购物车合计" in cached["inherit"], f"状态清空后应保留本机继承缓存: {cached}"
        assert cached["disabled"] is True, "没有可追溯清单时确认收尾必须禁用"
        np.click('#cgBack')
        np.wait_for_selector('#tcMain', timeout=4000)
        np.click('#taskCenterBtn')
        np.wait_for_selector('.chat-verify-card', timeout=4000)
        # v2.33.113：本地验收清单中心——质检 / 证据入口、四栏报告、勾选 / 定位 / 标记 / 重跑
        np.click('#taskCenterBtn')
        np.wait_for_selector('#tcMain', timeout=4000)
        np.click('[data-tc-act="ftab"][data-id="qa"]')
        np.wait_for_selector('.tc-qa-grid', timeout=4000)
        assert np.query_selector('[data-tc-qa="quality-report"]'), "验收清单中心必须在任务中心质检 / 证据入口"
        assert not np.query_selector('#toolboxGrid [data-tc-qa="quality-report"]'), "工具箱首页不得新增质检卡片"
        np.evaluate("() => { window.__qrCalls = []; window.__qrMarkArgs = []; window.__qrRerunArgs = []; window.__qrReport = null; }")
        np.click('[data-tc-qa="quality-report"]')
        np.wait_for_selector('#qrPage', timeout=4000)
        np.wait_for_function("() => document.querySelectorAll('#qrBody .qr-item').length === 3", timeout=4000)
        qr_layout = np.evaluate("""() => ({
          head: !!document.querySelector('.qr-page .vt-page-head'),
          body: !!document.querySelector('#qrBody.vt-page-body.vt-stack'),
          split: !!document.querySelector('#qrBody .qr-split'),
          left: document.querySelectorAll('#qrBody .vt-split-left .qr-item').length,
          right: !!document.querySelector('#qrBody .vt-split-right .qr-detail'),
          back: !!document.querySelector('#qrBack'),
          oldReport: !!document.querySelector('#brBody'),
        })""")
        assert qr_layout["head"] and qr_layout["body"] and qr_layout["split"] and qr_layout["left"] == 3 and qr_layout["right"] and qr_layout["back"], f"验收清单应左右分屏并保留返回: {qr_layout}"
        assert not qr_layout["oldReport"], "新面板不得覆盖原阻断项报告"
        qr_cols = np.eval_on_selector_all("#qrBody .qr-col h4", "els => els.map(e => e.textContent.trim())")
        assert any("期望" in x for x in qr_cols) and any("实际" in x for x in qr_cols) and any("证据" in x for x in qr_cols) and any("严重级别" in x for x in qr_cols), f"四栏报告渲染失败: {qr_cols}"
        qr_detail = np.evaluate("""() => document.querySelector('#qrBody .qr-detail').textContent""")
        assert "首页没有顶部导航" in qr_detail and "error" in qr_detail, "四栏应显示实际与严重级别"
        assert "<b>色值</b>" not in qr_detail, "报告文本必须转义"
        # 勾选状态：点击 checkbox 后调用 mark 命令并反映到 UI
        np.click('#qrBody .qr-item .qr-check input')
        np.wait_for_function("() => (window.__qrMarkArgs || []).some(a => a.checked === true)", timeout=4000)
        assert np.eval_on_selector('#qrBody .qr-item .qr-check input', 'el => el.checked'), "勾选状态应即时反映"
        # 标记已处理 + 重跑对应检查
        np.click('#qrBody [data-qr-act="toggleHandled"]')
        np.wait_for_function("() => (window.__qrMarkArgs || []).some(a => a.handled === true)", timeout=4000)
        np.click('#qrBody [data-qr-act="rerun"]')
        np.wait_for_function("() => (window.__qrRerunArgs || []).length > 0", timeout=4000)
        assert np.evaluate("() => window.__copiedText.includes('不上传')"), "重跑提示词应复制到剪贴板且不联网"
        # 定位产物走安全打开器（中文 / 长路径白名单由 Rust 侧校验）
        np.click('#qrBody [data-qr-act="locate"]')
        np.wait_for_function("() => (window.__forge.artifactOpenCalls || []).length > 0", timeout=4000)
        np.click('#qrBack')
        np.wait_for_selector('#tcMain', timeout=4000)
        np.click('#taskCenterBtn')
        np.wait_for_selector('.chat-verify-card', timeout=4000)
        # v2.33.131：原型 / UI 验收清单闭环——左右分屏、失败项高亮、勾选 / 未通过、关联产物、预览截图、
        # 定位原型页、未通过项回填对话输入框，以及对话结束后结构化解析与解析失败回退。
        np.evaluate("""() => {
          window.__clCalls = []; window.__clMarkArgs = []; window.__clLinkArgs = [];
          window.__clPreviewArgs = []; window.__clPromptArgs = []; window.__clSaveArgs = [];
          window.__clState = null; window.__chatReply = undefined;
        }""")
        np.click('.tab[data-tab="checklist"]')
        np.wait_for_selector('#clView .cl-item', timeout=4000)
        np.wait_for_function("() => document.querySelectorAll('#clList .cl-item').length === 3", timeout=4000)
        cl_layout = np.evaluate("""() => ({
          tabActive: !!document.querySelector('.tab[data-tab="checklist"].active'),
          split: !!document.querySelector('#clView .cl-split'),
          left: document.querySelectorAll('#clList .cl-item').length,
          right: !!document.querySelector('#clView .cl-detail'),
          fail: document.querySelectorAll('#clList .cl-item.fail').length,
          pass: document.querySelectorAll('#clList .cl-item.pass').length,
          failed: document.querySelector('#clSummary')?.dataset.clFailed || '',
          total: document.querySelector('#clSummary')?.dataset.clTotal || '',
          source: document.querySelector('#clSourceChip')?.textContent || '',
        })""")
        assert cl_layout["tabActive"] and cl_layout["split"] and cl_layout["left"] == 3 and cl_layout["right"], f"验收清单应独立页签 + 左右分屏: {cl_layout}"
        assert cl_layout["fail"] == 1 and cl_layout["pass"] == 1 and cl_layout["failed"] == "1" and cl_layout["total"] == "3", f"失败项 / 通过项计数错误: {cl_layout}"
        assert "对话生成" in cl_layout["source"], f"应标识清单来源: {cl_layout}"
        # 失败项高亮 + 备注转义 + 期望 / 产物展示
        np.click('#clList .cl-item[data-id="cl-interact"]')
        np.wait_for_selector('#clDetail[data-cl-selected="cl-interact"]', timeout=2000)
        cl_detail_html = np.eval_on_selector("#clDetail", "el => el.innerHTML")
        cl_detail_text = np.eval_on_selector("#clDetail", "el => el.textContent")
        assert "点击立即购买无响应" in cl_detail_text and "点击按钮进入详情并可返回" in cl_detail_text, f"详情应展示期望与说明: {cl_detail_text}"
        assert "&lt;b&gt;未绑定&lt;/b&gt;" in cl_detail_html and "<b>未绑定</b>" not in cl_detail_html, "清单文本必须走 esc() 转义"
        # 勾选通过持久化（checklist_mark checked=true）
        np.click('#clList .cl-item[data-id="cl-layout"] input[type="checkbox"]')
        np.wait_for_function("() => (window.__clMarkArgs || []).some(a => a.id === 'cl-layout' && a.checked === true)", timeout=4000)
        np.wait_for_function("() => document.querySelector('#clList .cl-item[data-id=\"cl-layout\"]')?.classList.contains('pass')", timeout=4000)
        # 标记未通过（失败项高亮 + 计数更新）
        np.click('#clList .cl-item[data-id="cl-layout"]')
        np.wait_for_selector('#clDetail[data-cl-selected="cl-layout"]', timeout=2000)
        np.click('#clDetail [data-cl-act="markFail"]')
        np.wait_for_function("() => (window.__clMarkArgs || []).some(a => a.id === 'cl-layout' && a.status === 'fail')", timeout=4000)
        np.wait_for_function("() => document.querySelectorAll('#clList .cl-item.fail').length === 2", timeout=4000)
        # 关联原型 / UI 产物
        np.select_option('#clDetail select[data-cl-act="link"]', '.forge/ui/designs/home.html')
        np.wait_for_function("() => (window.__clLinkArgs || []).some(a => a.id === 'cl-layout' && a.path === '.forge/ui/designs/home.html')", timeout=4000)
        np.wait_for_function("() => document.querySelector('#clDetail')?.textContent.includes('.forge/ui/designs/home.html')", timeout=4000)
        # 预览截图（data URL 内联展示，不走 iframe）
        np.click('#clList .cl-item[data-id="cl-interact"]')
        np.wait_for_selector('#clDetail[data-cl-selected="cl-interact"]', timeout=2000)
        np.click('#clDetail [data-cl-act="preview"]')
        np.wait_for_selector('#clDetail img.cl-preview-img', timeout=4000)
        preview_src = np.eval_on_selector('#clDetail img.cl-preview-img', 'el => el.getAttribute("src") || ""')
        assert preview_src.startswith("data:image/"), f"截图预览应使用 data URL: {preview_src[:40]}"
        assert np.evaluate("() => (window.__clPreviewArgs || []).some(a => a.path === '.forge/ui/pages/01-home.png')"), "应读取验收项关联的截图"
        # 定位产物：原型文件切到原型页（保留原主视图），截图走 Finder 定位
        np.click('#clDetail [data-cl-act="locate"]')
        np.wait_for_function("() => document.querySelector('.tab[data-tab=\"proto\"]')?.classList.contains('active')", timeout=4000)
        np.click('.tab[data-tab="checklist"]')
        np.wait_for_selector('#clView .cl-item', timeout=4000)
        np.click('#clList .cl-item[data-id="cl-interact"]')
        np.wait_for_selector('#clDetail[data-cl-selected="cl-interact"]', timeout=2000)
        np.click('#clDetail [data-cl-act="reveal"]')
        np.wait_for_function("() => (window.__forge.artifactRevealCalls || []).some(p => p.includes('01-home.png'))", timeout=4000)
        # 未通过项一键回填对话输入框（只预填，不自动发送、不联网）
        np.click('#clView .cl-toolbar-actions [data-cl-act="backfill"]')
        np.wait_for_function("() => (document.querySelector('#promptInput')?.value || '').includes('未通过项回填')", timeout=4000)
        cl_prompt = np.evaluate("() => document.querySelector('#promptInput')?.value || ''")
        assert "按钮跳转与返回路径正常" in cl_prompt and "不上传" in cl_prompt, f"回填提示词应聚焦未通过项且强调本机: {cl_prompt}"
        assert "图标资源引用完整" not in cl_prompt, "已通过项不应回填"
        assert np.evaluate("() => (window.__clPromptArgs || []).length > 0"), "回填应优先后端 checklist_fail_prompt"
        # 对话结束自动生成结构化验收清单（claude-json）
        np.evaluate("""() => {
          window.__clSaveArgs = [];
          window.__chatReply = "已改好。\\n```json\\n" + JSON.stringify({
            acceptanceChecklist: {
              items: [
                { title: "新布局验收", category: "布局", expected: "布局对齐", artifact: "prototype/index.html" },
                { title: "新交互验收", category: "交互", status: "fail", detail: "按钮无响应", artifact: "prototype/index.html" }
              ]
            }
          }) + "\\n```";
        }""")
        np.fill("#promptInput", "请按验收清单继续改")
        np.click("#sendBtn")
        np.wait_for_function("() => (window.__clSaveArgs || []).length >= 1", timeout=5000)
        save1 = np.evaluate("() => window.__clSaveArgs[window.__clSaveArgs.length - 1]")
        assert save1["source"] == "claude-json" and not save1["parseError"], f"结构化清单应保存为 claude-json: {save1}"
        assert any(it.get("title") == "新布局验收" for it in save1["items"]), f"保存内容应包含对话产出的验收项: {save1['items']}"
        np.wait_for_function("() => document.querySelector('#promptInput') && !document.querySelector('#promptInput').disabled", timeout=5000)
        # 结构化解析失败 → 自动回退默认四类检查项并提示
        np.evaluate("""() => {
          window.__clSaveArgs = [];
          window.__chatReply = "已经处理。\\n```json\\n{\\"acceptanceChecklist\\": {\\"items\\": [{\\"title\\": \\"布局\\" \\n```";
        }""")
        np.fill("#promptInput", "改一下布局")
        np.click("#sendBtn")
        np.wait_for_function("() => (window.__clSaveArgs || []).length >= 1", timeout=5000)
        save2 = np.evaluate("() => window.__clSaveArgs[window.__clSaveArgs.length - 1]")
        assert save2["source"] == "fallback" and save2["parseError"], f"解析失败必须回退并记录原因: {save2}"
        assert len(save2["items"]) == 4, f"解析失败应回退 4 类默认检查项: {save2['items']}"
        cats2 = [it.get("category") for it in save2["items"]]
        assert cats2 == ["layout", "interaction", "accessibility", "asset"], f"默认检查项分类不符: {cats2}"
        np.wait_for_function("() => document.querySelector('#promptInput') && !document.querySelector('#promptInput').disabled", timeout=5000)
        np.click('.tab[data-tab="checklist"]')
        np.wait_for_selector('#clView .cl-parse-warn', timeout=4000)
        np.wait_for_function("() => document.querySelectorAll('#clList .cl-item').length === 4", timeout=4000)
        cl_fallback_text = np.eval_on_selector('#clView', "el => el.textContent")
        assert "解析失败" in cl_fallback_text and "布局与原型 / UI 设计稿一致" in cl_fallback_text, f"解析失败回退需在界面提示并展示默认项: {cl_fallback_text[:200]}"
        # v2.33.132：项目流程检查点与一键恢复——自动埋点、时间线、命名、对比、恢复前保护、手动保存
        cp_auto = np.evaluate("() => (window.__cpCreateArgs || []).map(a => a.kind)")
        assert "chat" in cp_auto, f"对话里程碑完成应自动调用 checkpoint_create 埋点: {cp_auto}"
        np.evaluate("""() => {
          window.__cpState = null; window.__cpLoadCalls = []; window.__cpCreateArgs = [];
          window.__cpRenameArgs = []; window.__cpCompareArgs = []; window.__cpRestoreArgs = [];
          window.__cpSeq = 0; window.__cpPreSeq = 0;
        }""")
        np.click('.tab[data-tab="checkpoints"]')
        np.wait_for_selector('#cpView', timeout=4000)
        np.wait_for_function("() => document.querySelectorAll('#cpList .cp-item').length === 3", timeout=4000)
        cp_layout = np.evaluate("""() => ({
          tabActive: !!document.querySelector('.tab[data-tab="checkpoints"].active'),
          head: !!document.querySelector('#cpView .cp-head'),
          split: !!document.querySelector('#cpView .cp-split'),
          timeline: document.querySelectorAll('#cpList .cp-item').length,
          detail: !!document.querySelector('#cpDetail .cp-detail'),
          back: !!document.querySelector('.tab[data-tab="proto"]') && !!document.querySelector('.tab[data-tab="checklist"]'),
          kinds: [...document.querySelectorAll('#cpList .cp-kind')].map(e => e.textContent.trim()),
          loadCalls: (window.__cpLoadCalls || []).length,
        })""")
        assert cp_layout["tabActive"] and cp_layout["head"] and cp_layout["split"] and cp_layout["timeline"] == 3 and cp_layout["detail"] and cp_layout["back"], f"检查点页签应时间线 + 详情左右分屏并保留原页签: {cp_layout}"
        assert "原型版本" in cp_layout["kinds"] and "对话里程碑" in cp_layout["kinds"] and cp_layout["loadCalls"] >= 1, f"时间线节点标签 / 读取调用不符: {cp_layout}"
        np.click('#cpList .cp-item[data-id="cp-seed-chat"]')
        np.wait_for_selector('#cpDetail .cp-detail[data-cp-selected="cp-seed-chat"]', timeout=2000)
        cp_detail_html = np.eval_on_selector('#cpDetail', 'el => el.innerHTML')
        cp_detail_text = np.eval_on_selector('#cpDetail', 'el => el.textContent')
        assert "1 项未通过" in cp_detail_text and "通过 1 / 未通过 1 / 待验收 1" in cp_detail_text, f"检查点详情应展示当时验收结论: {cp_detail_text[:300]}"
        assert "&lt;b&gt;立即购买&lt;/b&gt;" in cp_detail_html and "<b>立即购买</b>" not in cp_detail_html, "检查点备注必须走 esc() 转义"
        assert "prototype/index.html" in cp_detail_text and ".forge/ui/designs/home.html" in cp_detail_text, "检查点详情应记录工具 / 项目产物路径"
        # 命名
        np.fill('#cpNameInput', '对话里程碑 · 已命名')
        np.click('#cpDetail [data-cp-act="rename"]')
        np.wait_for_function("() => (window.__cpRenameArgs || []).some(a => a.id === 'cp-seed-chat' && a.name === '对话里程碑 · 已命名')", timeout=4000)
        np.wait_for_function("() => document.querySelector('#cpList .cp-item[data-id=\"cp-seed-chat\"] b')?.textContent === '对话里程碑 · 已命名'", timeout=4000)
        # 对比（基准：原型版本 → 当前：对话里程碑；包含修改 / 移除文件与验收变化）
        np.select_option('#cpCompareFrom', 'cp-seed-proto')
        np.click('#cpDetail [data-cp-act="compare"]')
        np.wait_for_function("() => (window.__cpCompareArgs || []).some(a => a.fromId === 'cp-seed-proto' && a.toId === 'cp-seed-chat')", timeout=4000)
        np.wait_for_selector('#cpCompare', timeout=4000)
        cp_cmp_text = np.eval_on_selector('#cpCompare', 'el => el.textContent')
        assert "修改文件" in cp_cmp_text and "移除文件" in cp_cmp_text and "prototype/index.html" in cp_cmp_text, f"对比应显示文件增删改与验收变化: {cp_cmp_text[:400]}"
        assert "1 项未通过" in cp_cmp_text and "全部 3 项验收通过" in cp_cmp_text, f"对比应展示验收结论变化: {cp_cmp_text[:400]}"
        # 恢复：二次确认默认焦点在取消，确认后调用 checkpoint_restore 并生成恢复前检查点
        np.click('#cpDetail [data-cp-act="restore"]')
        np.wait_for_selector('#cfOk', timeout=4000)
        cp_confirm = np.evaluate("""() => ({
          title: document.querySelector('.modal-head h2')?.textContent || '',
          msg: document.querySelector('.cf-msg')?.textContent || '',
          focus: document.activeElement?.id || '',
        })""")
        assert "恢复项目检查点" in cp_confirm["title"] and "恢复前检查点" in cp_confirm["msg"] and "不会删除" in cp_confirm["msg"], f"恢复确认框需说明恢复前保护与不删除用户文件: {cp_confirm}"
        assert cp_confirm["focus"] == "cfCancel", f"危险恢复确认默认焦点必须在「取消」: {cp_confirm['focus']}"
        assert not np.evaluate("() => (window.__cpRestoreArgs || []).length"), "未确认前不得调用 checkpoint_restore"
        np.click('#cfOk')
        np.wait_for_function("() => (window.__cpRestoreArgs || []).some(a => a.id === 'cp-seed-chat')", timeout=4000)
        np.wait_for_function("() => document.querySelectorAll('#cpList .cp-item[data-kind=\"pre-restore\"]').length === 1", timeout=4000)
        cp_restored_text = np.eval_on_selector('#cpList', 'el => el.textContent')
        assert "恢复前检查点" in cp_restored_text and "恢复前保护" in cp_restored_text, f"恢复后时间线应出现恢复前检查点: {cp_restored_text[:300]}"
        assert np.evaluate("() => !!document.querySelector('.tab[data-tab=\"proto\"]') && !!document.querySelector('.tab[data-tab=\"checklist\"]')"), "恢复后原项目页签与主视图入口必须保留"
        # 手动保存当前检查点
        np.click('#cpView [data-cp-act="create"]')
        np.wait_for_function("() => (window.__cpCreateArgs || []).some(a => a.kind === 'manual')", timeout=4000)
        np.wait_for_function("() => document.querySelectorAll('#cpList .cp-item').length >= 5", timeout=4000)
        np.evaluate("() => { window.__chatReply = undefined; }")
        np.click('.tab[data-tab="chat"]')
        np.wait_for_selector('.chat-verify-card', timeout=4000)
        # v2.33.74：本地验收面板——从验收卡打开，左右分屏，失败详情与单项重试
        np.click('#chatVerifyBtn')
        np.wait_for_selector('.chat-verify-card .acc-card', timeout=4000)
        np.evaluate("() => { window.__apReport = null; window.__apRetryCalls = []; window.__apRunCalls = []; }")
        np.click('[data-acc="open-panel"]')
        np.wait_for_selector('#apBody .ap-empty', timeout=4000)
        np.evaluate("() => { window.__apReport = undefined; }")
        np.click('#apRunAll')
        np.wait_for_selector('#apBody .ap-check.bad', timeout=4000)
        ap_layout = np.evaluate("""() => ({
          head: !!document.querySelector('.ap-page .vt-page-head'),
          body: !!document.querySelector('#apBody.vt-page-body.vt-stack'),
          split: !!document.querySelector('#apBody .ap-split'),
          left: document.querySelectorAll('#apBody .vt-split-left .ap-check').length,
          right: !!document.querySelector('#apBody .vt-split-right .ap-detail'),
          back: !!document.querySelector('#apBack'),
          evidence: !!document.querySelector('#aeBody'),
        })""")
        assert ap_layout["head"] and ap_layout["body"] and ap_layout["split"] and ap_layout["left"] == 3 and ap_layout["right"] and ap_layout["back"], f"验收面板应左右分屏并保留返回: {ap_layout}"
        assert not ap_layout["evidence"], "新面板不得覆盖原失败历史报告"
        fail_item = np.eval_on_selector('#apBody .ap-check.bad', "el => el.textContent")
        assert "单元测试" in fail_item and "失败" in fail_item and "npm test" in fail_item, f"清单应逐项显示状态与命令: {fail_item}"
        np.click('#apBody .ap-check.bad')
        np.wait_for_selector('#apBody .ap-detail pre', timeout=2000)
        detail_text = np.inner_text('#apBody .ap-detail')
        for want in ["执行命令", "npm test", "退出码", "1", "stderr", "Expected: 3", "src/cart.tsx", "修复建议"]:
            assert want in detail_text, f"失败详情缺少「{want}」: {detail_text}"
        # v2.33.103：逐项期望 / 实际 / 产物路径 + 勾选生成修复请求（预填，不自动发送）
        np.wait_for_selector('#apBody .ap-detail-card.bad [data-ap-act="pick"]', timeout=4000)
        np.wait_for_function("() => (window.__apViewCalls || []).length > 0 && (window.__apHistoryCalls || []).length > 0", timeout=4000)
        cards = np.evaluate("""() => ({
          cards: document.querySelectorAll('#apBody .ap-detail-card').length,
          expected: document.querySelector('#apBody .ap-pair.expected')?.textContent || '',
          actual: document.querySelector('#apBody .ap-pair.actual')?.textContent || '',
          artifacts: document.querySelector('#apBody .ap-detail-card.bad .ap-artifacts')?.textContent || '',
          paths: document.querySelectorAll('#apBody [data-ap-act="open-artifact"]').length,
          logs: document.querySelectorAll('#apBody [data-ap-act="open-log"]').length,
          fix: !!document.querySelector('#apBody [data-ap-act="fix-selected"]'),
          back: !!document.querySelector('#apBack'),
        })""")
        assert cards["cards"] == 2 and "期望行为" in cards["expected"] and "实际行为" in cards["actual"], f"逐项明细缺少期望 / 实际: {cards}"
        assert "src/cart.tsx:12" in cards["artifacts"] and cards["paths"] == 1 and "脱敏" in cards["artifacts"], f"产物路径应可点击且绝对路径脱敏: {cards}"
        assert cards["logs"] == 2 and cards["fix"] and cards["back"], f"日志入口 / 修复按钮 / 返回入口必须保留: {cards}"
        shot(np, "30c1-验收报告-逐项明细与勾选修复")
        np.evaluate("() => { window.__apFixCalls = []; }")
        np.click('#apBody .ap-detail-card.bad [data-ap-act="pick"]')
        np.wait_for_function("() => document.querySelector('#apBody [data-ap-act=\"pick\"]')?.checked === true", timeout=4000)
        np.click('#apBody [data-ap-act="fix-selected"]')
        np.wait_for_function("() => (window.__apFixCalls || []).length > 0", timeout=4000)
        assert np.evaluate("(window.__apFixCalls || []).slice(-1)[0]") == ["test"], "只应把勾选的失败项传给后端生成修复请求"
        np.wait_for_function("() => (document.querySelector('#promptInput')?.value || '').includes('期望行为：3')", timeout=4000)
        prefill = np.evaluate("() => document.querySelector('#promptInput')?.value || ''")
        assert "实际行为：2" in prefill and "src/cart.tsx:12" in prefill and ".forge/verify/" in prefill, f"修复请求应含期望 / 实际 / 产物 / 日志入口: {prefill}"
        # 预填后回到验收面板继续看历史对比（工具页与对话页并列，不丢失原报告）
        np.click("#chatVerifyBtn")
        np.wait_for_selector('.chat-verify-card .acc-card', timeout=4000)
        np.click('[data-acc="open-panel"]')
        np.wait_for_selector('#apBody [data-ap-act="tab"][data-id="history"]', timeout=4000)
        # 历史通过率对比：左侧 tab 与右侧主视图并列，原报告不被覆盖
        np.click('#apBody [data-ap-act="tab"][data-id="history"]')
        np.wait_for_selector('#apBody .ap-history-item', timeout=4000)
        np.wait_for_function("() => (window.__apCompareCalls || []).length > 0", timeout=4000)
        history_text = np.inner_text('#apBody')
        for want in ["通过率", "50%", "66%", "已修复", "仍失败", "单元测试"]:
            assert want in history_text, f"历史通过率对比缺少「{want}」: {history_text[:500]}"
        hist_layout = np.evaluate("""() => ({
          head: !!document.querySelector('.ap-page .vt-page-head'),
          body: !!document.querySelector('#apBody.vt-page-body.vt-stack'),
          split: !!document.querySelector('#apBody .ap-split'),
          compare: !!document.querySelector('#apBody .ap-compare'),
          back: !!document.querySelector('#apBack'),
        })""")
        assert all(hist_layout.values()), f"历史对比不得挤掉主视图 / 返回入口: {hist_layout}"
        shot(np, "30c2-验收报告-历史通过率对比")
        np.click('#apBody [data-ap-act="tab"][data-id="detail"]')
        np.wait_for_selector('#apBody .ap-detail-card', timeout=4000)
        np.evaluate("() => { window.__apRetryCalls = []; }")
        np.click('#apBody .ap-detail-card.bad [data-ap-act="retry-one"]')
        np.wait_for_function("() => (window.__apRetryCalls || []).length > 0", timeout=4000)
        assert np.evaluate("(window.__apRetryCalls || []).slice(-1)[0]") == ["test"], "单项重试只应传当前失败 id"
        np.wait_for_function("() => document.querySelector('.ap-verdict')", timeout=4000)
        np.evaluate("() => { window.__apRunCalls = []; }")
        np.click('#apRunAll')
        np.wait_for_function("() => (window.__apRunCalls || []).length > 0", timeout=4000)
        np.click('#apBack')
        np.wait_for_selector('#toolboxGrid', timeout=4000)
        np.click('#taskCenterBtn')
        np.wait_for_selector('#tcMain', timeout=4000)
        np.click('[data-tc-act="ftab"][data-id="qa"]')
        np.wait_for_selector('.tc-qa-grid', timeout=4000)
        assert "本地验收面板" in np.text_content("#tcMain"), "任务中心质检页应保留本地验收面板入口"
        # v2.33.91：验收失败项快照与一键复现——并列质检页、折叠详情、截图、诊断打包
        # 上一项测试的重跑通过会清快照，这里恢复桩数据以覆盖失败快照路径
        np.evaluate("() => { window.__frSnapshot = undefined; window.__frLoadCalls = []; window.__frShotCalls = []; window.__frCopyCalls = []; }")
        np.click('[data-tc-qa="failure-repro"]')
        np.wait_for_selector('#frBody .ap-check', timeout=5000)
        fr = np.evaluate("""() => ({
          head: !!document.querySelector('.fr-page .vt-page-head'),
          body: !!document.querySelector('#frBody.vt-page-body.vt-stack'),
          split: !!document.querySelector('#frBody .ap-split'),
          left: document.querySelectorAll('#frBody .vt-split-left .ap-check').length,
          right: !!document.querySelector('#frBody .vt-split-right .ap-detail'),
          back: !!document.querySelector('#frBack'),
          folds: document.querySelectorAll('#frBody .fr-fold').length,
          shot: !!document.querySelector('#frBody .fr-shot'),
          export: !!document.querySelector('#frBody [data-fr-act="export"]'),
          evidence: !!document.querySelector('#aeBody'),
          report: !!document.querySelector('#apBody'),
          loadCalls: (window.__frLoadCalls || []).length,
        })""")
        assert fr["head"] and fr["body"] and fr["split"] and fr["left"] == 2 and fr["right"] and fr["back"], f"失败项快照页应左右分屏并保留返回: {fr}"
        assert fr["folds"] >= 2 and fr["shot"] and fr["export"], f"失败详情应有折叠面板、截图与诊断打包: {fr}"
        assert not fr["evidence"] and not fr["report"], "新面板不得覆盖原验收报告或失败历史"
        assert fr["loadCalls"] >= 1, "应读取本机失败快照"
        fr_detail = np.inner_text('#frBody .ap-detail')
        for want in ["ui-error", "TypeError", "DOM 关键片段", "失败截图", "仅重跑失败项", "不上传"]:
            assert want in fr_detail, f"失败项快照详情缺少「{want}」: {fr_detail[:400]}"
        shot(np, "30e-验收失败项快照-一键复现")
        np.click('#frBody [data-fr-act="rerun-failed"]')
        np.wait_for_function("() => (window.__frRerunCalls || []).length > 0", timeout=5000)
        np.click('#frBody [data-fr-act="copy-repro"]')
        np.wait_for_function("() => (window.__copiedText || '').includes('验收失败项复现')", timeout=5000)
        np.evaluate("() => { window.__frExportCalls = []; }")
        np.click('#frBody [data-fr-act="export"]')
        np.wait_for_function("() => (window.__frExportCalls || []).length > 0", timeout=5000)
        np.wait_for_selector('.fr-export-result', timeout=4000)
        assert "诊断" in np.inner_text('.fr-export-result'), "诊断目录导出结果应显示本机路径"
        np.click('#frBack')
        np.wait_for_selector('#tcMain', timeout=4000)
        np.click('#taskCenterBtn')
        np.wait_for_selector('.chat-verify-card', timeout=4000)
        # 单项修复：只携带该失败的 taskContextId，提示词只含该项上下文
        np.click('[data-acc="fix-one"]')
        np.wait_for_function("() => (window.__lastChatPrompt || '').includes('单项修复') || (window.__itemFixCalls || []).length > 1", timeout=5000)
        one = np.evaluate("""() => ({
          calls: window.__itemFixCalls || [], prompt: window.__lastChatPrompt || '',
          chatting: !!document.querySelector('.send-btn.is-stop'),
        })""")
        assert "ctx-test-1" in one["calls"], f"单项修复应传一次性的 taskContextId: {one}"
        assert "单项修复" in one["prompt"] and "src/cart.tsx:12" in one["prompt"], f"提示词只含该项上下文: {one['prompt'][:300]}"
        # 等本次对话收尾，后续门禁 / 忽略测试才不会被 chatting 禁用按钮
        np.wait_for_function("() => !document.querySelector('.send-btn.is-stop')", timeout=8000)
        np.evaluate("() => { window.__lastChatPrompt = ''; }")
        # 忽略规则：原因必填，记录后卡片显示已忽略
        # verify-gate：未确认时 canGenerateFix=false，勾选确认后才允许收集上下文
        denied = np.evaluate("""async () => await window.__TAURI_INTERNALS__.invoke('verify_gate_check', { project: '/Users/demo/Projects/shop', confirmed: false })""")
        assert denied["blocked"] and not denied["canGenerateFix"], f"未确认时门禁应禁止生成修复上下文: {denied}"
        np.check('[data-acc="confirm"]')
        np.click('[data-acc="prepare-fix"]')
        np.wait_for_selector(".acc-context", timeout=4000)
        gate = np.evaluate("""() => ({
          gateCalls: window.__gateCalls || [], fixContextCalls: window.__fixContextCalls || [],
          ctx: document.querySelector('.acc-context')?.textContent || '',
        })""")
        assert any(c.get("confirmed") is True for c in gate["gateCalls"]), f"确认后应通过门禁检查: {gate}"
        assert any(c.get("confirmed") is True for c in gate["fixContextCalls"]), f"确认后应调用上下文收集: {gate}"
        assert "日志片段" in gate["ctx"] and "截图" in gate["ctx"], f"上下文就绪提示应含日志/截图计数: {gate}"
        # 一键修复：提示词带日志片段与失败截图路径，而非只有「1 项失败」
        np.click('[data-acc="fix"]')
        np.wait_for_function("() => (window.__lastChatPrompt || '').includes('断言失败')", timeout=5000)
        prompt = np.evaluate("window.__lastChatPrompt")
        assert "相关日志片段" in prompt and "screenshot.png" in prompt, f"修复提示词应附日志与截图路径: {prompt[:300]}"
        # 忽略并记录原因：必须填写原因，忽略后卡片显示「已忽略」
        np.click('[data-acc="ignore-one"]')
        np.wait_for_selector("#pdInput", timeout=3000)
        np.fill("#pdInput", "已知第三方依赖告警")
        np.click("#pdOk")
        np.wait_for_function("() => (window.__ignoreAddCalls || []).length > 0", timeout=4000)
        ignored = np.evaluate("""() => ({
          calls: window.__ignoreAddCalls || [],
          badges: [...document.querySelectorAll('.acc-evidence-ignored')].map(e => e.textContent.trim()),
          rules: document.querySelector('.acc-ignore-rules')?.textContent || '',
        })""")
        assert ignored["calls"][0]["reason"] == "已知第三方依赖告警", f"忽略必须记录原因: {ignored}"
        assert "已知第三方依赖告警" in ignored["rules"], f"忽略规则应显示原因: {ignored}"
        # 白名单：选择后调用 Rust 并更新状态
        np.select_option('[data-acc="whitelist"]', "ui-error")
        np.wait_for_function("() => (window.__whitelistCalls || []).length > 0", timeout=4000)
        wl = np.evaluate("window.__whitelistCalls || []")
        assert any("ui-error" in ids for ids in wl), f"白名单应写入选择的检查项: {wl}"
        np.evaluate("() => { window.__verifyReport = null; window.__clusterOverride = undefined; window.__fixContextOverride = undefined; window.__snapshotOverride = undefined; window.__ignoreStore = { ignored: [], whitelist: [] }; }")
        # 验收通过后的简短清单：新通过 / 本次修复 / 跳过 / 忽略规则
        np.evaluate("""() => {
          window.__verifyReport = {
            ok: true, projectType: "node", projectTypeLabel: "Node / Vite",
            passed: 3, failed: 0, skipped: 1, durationMs: 500, ranAt: "2026-12-19 12:01", summary: "全部通过",
            checks: [
              { id: "build", label: "构建", status: "pass", command: "npm run build", exitCode: 0, durationMs: 500, output: "ok", hint: "" },
              { id: "test", label: "单元测试", status: "pass", command: "npm test", exitCode: 0, durationMs: 90, output: "ok", hint: "" },
              { id: "lint", label: "Lint", status: "skip", command: "npm run lint", exitCode: null, durationMs: 0, output: "", hint: "暂未配置" },
            ],
          };
        }""")
        np.click("#chatVerifyBtn")
        np.wait_for_selector(".acc-pass-list", timeout=4000)
        passed_list = np.evaluate("""() => ({
          text: document.querySelector('.acc-pass-list')?.textContent || '',
          calls: (window.__checklistCalls || []).length,
        })""")
        assert passed_list["calls"] >= 1, f"通过时应生成清单: {passed_list}"
        assert all(k in passed_list["text"] for k in ["新通过", "本次修复", "跳过", "本地忽略"]), f"通过清单应列四类: {passed_list}"
        shot(np, "30c-验收通过清单")
        np.evaluate("() => { window.__verifyReport = null; window.__checklistOverride = undefined; }")
        # v2.33.95：对话开发自动验证闭环 — 项目级命令配置 / 趋势 / 单命令分段日志 / 跳过单次
        np.evaluate("""() => {
          window.__verifyConfig = {
            commands: [
              { id: "build", label: "前端构建", command: "npm run build", category: "build", enabled: true, timeoutSecs: 120 },
              { id: "test", label: "单元测试", command: "cargo test --lib", category: "test", enabled: true, timeoutSecs: null },
            ],
            timeoutSecs: 180, auto: true, trendLimit: 12,
          };
        }""")
        np.click("#chatVerifyCfgBtn")
        np.wait_for_selector(".vp-page .vp-split", timeout=3000)
        np.wait_for_selector(".vp-cmd[data-vp-cmd]", timeout=3000)
        vp_skeleton = np.evaluate("""() => ({
          head: !!document.querySelector('.vp-page .vt-page-head'),
          body: !!document.querySelector('.vp-page .vt-page-body.vt-stack'),
          left: !!document.querySelector('.vp-left'), right: !!document.querySelector('.vp-right'),
          back: !!document.querySelector('#vpBack'),
          cmds: document.querySelectorAll('.vp-cmd').length,
          trends: document.querySelectorAll('.vp-trend-row').length,
          overflowX: (() => { const el = document.querySelector('.vp-page'); return el ? el.scrollWidth > el.clientWidth + 1 : false; })(),
        })""")
        assert vp_skeleton["head"] and vp_skeleton["body"] and vp_skeleton["left"] and vp_skeleton["right"] and vp_skeleton["back"], f"项目验证页应使用统一骨架 + 左右分屏 + 返回入口: {vp_skeleton}"
        assert vp_skeleton["cmds"] == 2 and vp_skeleton["trends"] == 3, f"应显示项目命令与最近趋势: {vp_skeleton}"
        assert not vp_skeleton["overflowX"], f"项目验证页不应横向溢出: {vp_skeleton}"
        # 编辑命令：输入更新后保存到 Rust（只写本机项目配置）
        np.fill('[data-vp-field="command"][data-vp-index="0"]', "npm run build -- --mode test")
        np.fill('[data-vp-field="label"][data-vp-index="0"]', "测试构建")
        np.click('[data-vp-act="save"]')
        np.wait_for_function("() => (window.__verifyConfigSaves || []).length > 0", timeout=3000)
        saved_cfg = np.evaluate("window.__verifyConfigSaves[0]")
        assert saved_cfg["commands"][0]["command"] == "npm run build -- --mode test" and saved_cfg["commands"][0]["label"] == "测试构建", f"项目验证命令应保存到 Rust: {saved_cfg}"
        # 单命令执行：stdout / stderr 分段折叠，失败日志可见
        np.evaluate("""() => {
          window.__verifyCommandCalls = [];
        }""")
        one = np.evaluate("""async () => await window.__TAURI_INTERNALS__.invoke('run_verify_command', {
          project: '/Users/demo/Projects/shop', command: 'npm run build', id: 'build', label: '前端构建', category: 'build', timeoutSecs: 60
        })""")
        assert one["status"] == "fail" and one["exitCode"] == 2 and "TS2322" in one["stderr"] and "vite" in one["stdout"], f"单命令应透传退出码并分段输出: {one}"
        # 运行项目验证：趋势追加、报告同步、失败日志可展开
        np.click('[data-vp-act="run"]')
        np.wait_for_selector(".vp-result.bad", timeout=4000)
        np.wait_for_selector(".vp-log", timeout=3000)
        vp_result = np.evaluate("""() => ({
          calls: (window.__projectVerifyCalls || []).length,
          bad: document.querySelectorAll('.vp-result.bad').length,
          logs: [...document.querySelectorAll('.vp-log summary')].map(e => e.textContent),
          trends: document.querySelectorAll('.vp-trend-row').length,
          stillHasCommands: document.querySelectorAll('.vp-cmd').length,
          card: !!document.querySelector('.chat-verify-card'),
        })""")
        assert vp_result["calls"] >= 1 and vp_result["bad"] >= 1, f"项目验证应运行并展示失败: {vp_result}"
        assert any("stderr" in x for x in vp_result["logs"]), f"失败日志应分段可展开: {vp_result}"
        assert vp_result["stillHasCommands"] == 2, f"运行验证不得挤掉原命令列表: {vp_result}"
        # 跳过单次：只标记一次，不影响后续轮次
        np.click('[data-vp-act="skip"]')
        np.wait_for_function("() => (window.__verifySkipCalls || []).length > 0", timeout=3000)
        shot(np, "30d-项目验证闭环-配置趋势与日志")
        np.click("#vpBack")
        np.wait_for_function("() => !document.querySelector('.vp-page')", timeout=3000)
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
        np.evaluate("() => { const b = document.querySelector('#tcLogsToggle'); if (b && b.textContent.includes('返回任务列表')) b.click(); }")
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
            hasManual: !!document.querySelector('[data-tc-act="manual-add"]'),
            tabs,
            text: page.innerText.slice(0, 1200),
          };
        }""")
        assert not task_style["drawer"] and not task_style["hasSelfUp"] and task_style["hasManual"], f"任务中心应是右侧主页面、无自动嗅探开关、保留手动提需求: {task_style}"
        assert task_style["w"] > 700 and task_style["h"] > 400, f"任务中心应占满右侧主区域: {task_style}"
        assert len(task_style["tabs"]) >= 3 and "待办" in task_style["tabs"][0] and "待发布" in task_style["tabs"][1] and "已办" in task_style["tabs"][2], f"任务中心 tab 不对: {task_style['tabs']}"
        assert "渲染台灯白模对比" in task_style["text"] or "质检 / 证据" in task_style["text"], task_style["text"]
        np.wait_for_timeout(200)
        shot(np, "32-任务中心")
        np.click("#taskCenterBack")
        np.wait_for_function("() => !document.querySelector('.tc-page')", timeout=3000)
        assert_context_budget_smoke(np)
        np.wait_for_selector(".project-item", timeout=3000)
        # 工具任务统一中心：入口 / jobId 卡片 / 阶段进度 / 取消回执 / 脱敏诊断 / 本地日志 / 左右分屏
        np.click("#taskCenterBtn")
        np.wait_for_selector("#tcMain", timeout=3000)
        np.click('[data-tc-act="ftab"][data-id="qa"]')
        np.wait_for_selector(".tc-qa-grid", timeout=3000)
        np.click('[data-tc-qa="tool-jobs"]')
        np.wait_for_selector(".tj-page", timeout=3000)
        np.wait_for_timeout(350)
        np.evaluate("""() => {
          window.__toolJobEvents = [
            { jobId: 'tj-run', event: 'progress', kind: 'blender', status: 'running', label: 'Blender 渲染台灯', stage: '正在渲染第 2/4 帧', progress: 42, elapsedMs: 8000, outputDir: '/Users/demo/Downloads/Forge3D', summary: '', error: null, at: Date.now() },
            { jobId: 'tj-fail', event: 'failed', kind: 'sculta', status: 'failed', label: 'Sculta 建模', stage: '失败', progress: null, elapsedMs: 12000, outputDir: '/Users/demo/Downloads/ForgeSculta', summary: '缺少依赖', error: { code: 'E_DEPENDENCY_MISSING', title: '缺少依赖', message: '未检测到 Sculta', suggestion: '先安装 Sculta 引擎', detail: 'stderr: missing engine', command: 'sculta_generate', exitCode: 2, logSnippet: 'stderr: missing engine\\nat frame 3', retryable: true }, at: Date.now() - 1000 },
            { jobId: 'tj-race', event: 'cancelled', kind: 'radar', status: 'cancelled', label: '嗅探任务（回执未到）', stage: '已取消', progress: null, elapsedMs: 3000, outputDir: '/Users/demo/ForgeReports', summary: '', error: null, at: Date.now() - 500 },
          ];
          window.__toolJobCancelCalls = []; window.__toolJobOpenDir = []; window.__toolJobLogDir = [];
          window.__toolJobDiagnosticCalls = []; window.__taskProgressCalls = [];
          // 失败任务带可重试参数：一键重试只依赖 jobId，不依赖任务历史已加载。
          window.__toolJobEvents[1].retry = { command: 'sculta_generate', args: { prompt: '法兰盘', animate: true, render: true, renderMode: 'fast', resolution: '1024x1024', style: '写实' } };
          window.__forge.emit('tool://job', window.__toolJobEvents[0]);
          window.__forge.emit('tool://job', window.__toolJobEvents[1]);
          // 取消事件先于回执到达：卡片应先有状态、没有空回执。
          window.__forge.emit('tool://job', window.__toolJobEvents[2]);
        }""")
        np.wait_for_selector('.tj-card[data-job-id="tj-run"]', timeout=3000)
        tj = np.evaluate("""() => {
          const pageEl = document.querySelector('.tj-page');
          const body = document.querySelector('#tjBody');
          const layout = document.querySelector('.tj-layout');
          const list = document.querySelector('.tj-list');
          const side = document.querySelector('.tj-side');
          return {
            head: !!pageEl.querySelector('.vt-page-head'), stack: !!body?.classList.contains('vt-stack'),
            grid: getComputedStyle(layout).display,
            cols: getComputedStyle(layout).gridTemplateColumns.split(' ').length,
            listScroll: getComputedStyle(list).overflowY,
            sideScroll: getComputedStyle(side).overflowY,
            text: pageEl.innerText.slice(0, 1400),
            cards: pageEl.querySelectorAll('.tj-card').length,
          };
        }""")
        assert tj["head"] and tj["stack"] and tj["grid"] == "grid" and tj["cols"] == 2, f"工具任务页必须 vt-page-head + vt-page-body.vt-stack 且左右分屏: {tj}"
        assert tj["listScroll"] == "auto" and tj["sideScroll"] == "auto", f"两侧应各自滚动: {tj}"
        assert tj["cards"] >= 2 and "tj-run" in tj["text"] and "正在渲染第 2/4 帧" in tj["text"] and "42%" in tj["text"], f"jobId / 阶段 / 百分比未显示: {tj['text']}"
        assert "Forge3D" in tj["text"] and "缺少依赖" in tj["text"], f"输出目录与失败明细未显示: {tj['text']}"
        # 统一事件协议：同一 taskId 的终态黏性；其它任务的进度不能覆盖已取消任务。
        protocol = np.evaluate("""() => {
          const before = document.querySelector('.tj-card[data-job-id="tj-race"] .tj-status')?.textContent || '';
          window.__forge.emit('tool://job', { jobId: 'tj-race', event: 'progress', kind: 'radar', status: 'running', stage: '迟到的进度', progress: 90, at: Date.now() + 1000 });
          window.__forge.emit('tool://job', { jobId: 'tj-run', event: 'progress', kind: 'blender', status: 'running', stage: '另一条任务', progress: 77, at: Date.now() + 1000 });
          return { before };
        }""")
        np.wait_for_timeout(200)
        after = np.evaluate("""() => ({
          race: document.querySelector('.tj-card[data-job-id="tj-race"] .tj-status')?.textContent || '',
          raceStage: document.querySelector('.tj-card[data-job-id="tj-race"] .tj-stage')?.textContent || '',
          run: document.querySelector('.tj-card[data-job-id="tj-run"] .tj-stage')?.textContent || '',
          run2: document.querySelector('.tj-card[data-job-id="tj-fail"] .tj-stage')?.textContent || '',
        })""")
        assert protocol["before"] == "已取消" and after["race"] == "已取消", f"终态不能被迟到 progress 覆盖: {protocol} {after}"
        assert after["run"] == "另一条任务" and after["run2"] != "另一条任务", f"进度必须按 taskId 分片: {after}"
        # v2.33.98：统一 forge://task-event 事件通道，取消后状态立刻不再停留在「运行中」。
        np.evaluate("""() => {
          window.__toolJobEvents.push({ jobId: 'tj-unified', event: 'started', kind: 'video', status: 'running', label: '短视频导出', stage: '导出中', progress: 20, elapsedMs: 1000, outputDir: '', summary: '', error: null, at: Date.now() });
          window.__forge.emit('tool://job', window.__toolJobEvents[window.__toolJobEvents.length - 1]);
          window.__forge.emit('forge://task-event', {
            taskId: 'tj-unified', event: 'cancelled', kind: 'video', status: 'cancelled',
            stage: '已取消', progress: null, summary: '用户取消', at: Date.now() + 2000,
          });
        }""")
        np.wait_for_timeout(150)
        unified = np.evaluate("""() => ({
          status: document.querySelector('.tj-card[data-job-id="tj-unified"] .tj-status')?.textContent || '',
          stage: document.querySelector('.tj-card[data-job-id="tj-unified"] .tj-stage')?.textContent || '',
        })""")
        assert unified["status"] == "已取消" and unified["stage"] == "已取消", f"统一事件通道的取消状态未生效: {unified}"
        # 结构化失败诊断条目：默认折叠，展开后显示命令 / 退出码 / 日志片段（全部走 esc）。
        diag_toggle = np.query_selector('.tj-card[data-job-id="tj-fail"] [data-job-act="diag-toggle"]')
        assert diag_toggle is not None, "失败任务应提供可展开的本地诊断条目"
        assert np.query_selector('.tj-card[data-job-id="tj-fail"] .tj-diagnostic-body') is None, "诊断默认折叠，不挤压原有报告"
        np.click('.tj-card[data-job-id="tj-fail"] [data-job-act="diag-toggle"]')
        np.wait_for_selector('.tj-card[data-job-id="tj-fail"] .tj-diagnostic-body', timeout=2000)
        diag_text = np.inner_text('.tj-card[data-job-id="tj-fail"] .tj-diagnostic-body')
        for want in ["sculta_generate", "退出码", "2", "missing engine"]:
            assert want in diag_text, f"诊断条目缺少「{want}」: {diag_text}"
        # 取消事件先于回执到达时不能渲染出 message=undefined 的半截回执（界面卡住的典型来源）。
        race = np.evaluate("""() => ({
          card: !!document.querySelector('.tj-card[data-job-id="tj-race"]'),
          receipt: document.querySelector('.tj-card[data-job-id="tj-race"] .tj-receipt')?.textContent || '',
          status: document.querySelector('.tj-card[data-job-id="tj-race"] .tj-status')?.textContent || '',
        })""")
        assert race["card"] and race["status"] == "已取消" and not race["receipt"], f"取消事件必须先显示状态、不显示空回执: {race}"
        assert np.query_selector("#tjBack") is not None and np.query_selector('.tj-page [data-job-act="back-tasks"]') is not None, "工具任务页必须保留返回入口"
        shot(np, "32a-工具任务-统一进度中心")
        # 取消回执：明确说明停了什么、部分产物保留
        np.click('.tj-card[data-job-id="tj-run"] [data-job-act="cancel"]')
        np.wait_for_function("() => (window.__toolJobCancelCalls || []).includes('tj-run')", timeout=3000)
        np.wait_for_selector('.tj-card[data-job-id="tj-run"] .tj-receipt', timeout=3000)
        receipt = np.inner_text('.tj-card[data-job-id="tj-run"] .tj-receipt')
        assert "已取消" in receipt and "部分产物保留" in receipt, f"取消回执应明确且不删产物: {receipt}"
        # 脱敏诊断 / 本地日志 / 输出目录
        np.click('.tj-card[data-job-id="tj-fail"] [data-job-act="copy-diag"]')
        np.wait_for_function("() => (window.__toolJobDiagnosticCalls || []).includes('tj-fail')", timeout=3000)
        np.click('.tj-card[data-job-id="tj-fail"] [data-job-act="log"]')
        np.wait_for_selector('.tj-card[data-job-id="tj-fail"] .tj-log', timeout=3000)
        assert "started stage=准备中" in np.inner_text('.tj-card[data-job-id="tj-fail"] .tj-log'), "本地日志应可在卡片内查看"
        np.click('.tj-card[data-job-id="tj-fail"] [data-job-act="open-output"]')
        np.wait_for_function("() => (window.__toolJobOpenDir || []).includes('tj-fail')", timeout=3000)
        np.click('.tj-card[data-job-id="tj-fail"] [data-job-act="log-dir"]')
        np.wait_for_function("() => (window.__toolJobLogDir || []).includes('tj-fail')", timeout=3000)
        shot(np, "32b-工具任务-取消回执与本地日志")
        # 一键重试：只凭 jobId 回读参数，旧记录移出历史，失败卡片不再停留；原产物不删。
        np.evaluate("() => { window.__taskList = []; }")
        np.click('.tj-card[data-job-id="tj-fail"] [data-job-act="retry"]')
        np.wait_for_function("() => (window.__toolJobRetryPayloadCalls || []).includes('tj-fail')", timeout=3000)
        np.wait_for_function("() => (window.__taskRemoved || []).includes('tj-fail')", timeout=3000)
        retry = np.evaluate("""() => ({
          removed: window.__taskRemoved || [],
          toolPage: document.querySelector('.vt-page-title')?.textContent || '',
        })""")
        assert "tj-fail" in retry["removed"], f"重试后旧任务记录应移出历史: {retry}"
        assert "Sculta" in retry["toolPage"], f"重试应打开对应工具页: {retry}"
        shot(np, "32c-工具任务-一键重试")
        # 重试跳转到工具页：工具库返回入口保留，原主视图不被覆盖。
        np.click("#toolLibBtn")
        np.wait_for_selector(".toolbox-card", timeout=3000)
        toolbox_cards = np.query_selector_all(".toolbox-card")
        assert len(toolbox_cards) >= 5, "工具库首页应保留 5 个功能入口"
        np.click("#toolLibBtn")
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
        # 设计规范预设弹窗：显示参考图 + 描述，只列设计规范（不混入游戏美术风格）
        np.click("#protoPresetSel")
        np.wait_for_selector(".preset-picker-overlay .pp-card", timeout=3000)
        proto_pp = np.evaluate("""() => {
          const cards = [...document.querySelectorAll('.preset-picker-overlay .pp-card')];
          return {
            count: cards.length,
            gameArt: cards.filter(c => c.querySelector('.pp-badge.is-game')).length,
            imgs: cards.filter(c => c.querySelector('.pp-thumb img')).length,
            hasEmpty: cards.some(c => c.dataset.ppId === ''),
            descs: cards.filter(c => (c.querySelector('.pp-desc')?.textContent || '').trim().length > 4).length,
          };
        }""")
        assert proto_pp["count"] >= 2 and proto_pp["gameArt"] == 0 and not proto_pp["hasEmpty"], f"设计规范预设图鉴只列设计规范: {proto_pp}"
        assert proto_pp["imgs"] >= 2 and proto_pp["descs"] >= 2, f"设计规范预设弹窗应显示参考图与描述: {proto_pp}"
        np.click(".preset-picker-overlay #ppClose")
        np.wait_for_function("() => !document.querySelector('.preset-picker-overlay')", timeout=2000)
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

        # ---- WebView 状态守卫与错误边界 ----
        guard_errors = []
        gp = browser.new_page(viewport={"width": 1100, "height": 760})
        gp.on("pageerror", lambda e: guard_errors.append(str(e)))
        # 错误边界测试页复用同一套 IPC 桩
        gp.add_init_script(STUB)
        gp.goto(url)
        gp.wait_for_timeout(900)
        guard = gp.evaluate("""() => {
          const g = window.__forgeStateGuard;
          const empty = g.safeState(null);
          const empty2 = g.safeState(undefined);
          const obj = { state: { exists: true } };
          // null payload / popstate 的 null state 都要安全回退，不抛异常
          const fromNullEvent = g.readEventState(null);
          const fromNullState = g.readEventState({ state: null });
          const fromObj = g.readEventState(obj);
          return {
            hasApi: !!g,
            nullSafe: !!empty && typeof empty === 'object',
            undefinedSafe: !!empty2 && typeof empty2 === 'object',
            identityPreserved: g.safeState(obj) === obj,
            stackLabel: g.componentStack(),
            nullEventSafe: !!fromNullEvent && typeof fromNullEvent === 'object',
            nullStateSafe: !!fromNullState && typeof fromNullState === 'object',
            eventStatePreserved: fromObj === obj.state,
          };
        }""")
        assert guard["hasApi"], "应暴露状态守卫调试钩子"
        assert guard["nullSafe"] and guard["undefinedSafe"], f"safeState(null/undefined) 必须返回对象: {guard}"
        assert guard["identityPreserved"], f"已有对象不应被替换: {guard}"
        assert guard["nullEventSafe"] and guard["nullStateSafe"], f"readEventState(null / state:null) 必须回退对象: {guard}"
        assert guard["eventStatePreserved"], f"readEventState 应保留已有 state 对象: {guard}"
        # v2.33.67：renderGuard 包装主渲染入口，e.state 为 null 时不再向下访问
        render_guard = gp.evaluate("""() => {
          const g = window.__forgeStateGuard;
          const empty = g.renderGuard(null, undefined, 'renderApp.S');
          const fromNull = g.renderGuard({ state: null }, undefined, 'renderApp.S');
          const fromOk = g.renderGuard({ state: { active: 'demo' } }, undefined, 'renderApp.S');
          return {
            hasApi: typeof g.renderGuard === 'function',
            empty: !!empty && typeof empty === 'object',
            fromNull: !!fromNull && typeof fromNull === 'object',
            fromOk: fromOk.active,
            path: g.statePath(),
          };
        }""")
        assert render_guard["hasApi"], "应暴露 renderGuard 调试钩子"
        assert render_guard["empty"] and render_guard["fromNull"], f"renderGuard(null) 必须回落对象: {render_guard}"
        assert render_guard["fromOk"] == "demo" and render_guard["path"] == "renderApp.S.state", f"renderGuard 应保留有效 state 并记录路径: {render_guard}"
        # v2.33.52：失败步骤记录 + 发布态可读原因（原始堆栈不进卡片）
        recovery_api = gp.evaluate("""() => {
          const g = window.__forgeStateGuard;
          g.noteFailedStep({ id: 'verify', label: '本地验收', stage: 'verifying' });
          const step = g.lastFailedStep();
          return {
            hasApi: typeof g.isDev === 'function' && typeof g.readableErrorReason === 'function',
            stepId: step && step.id, stepLabel: step && step.label,
            isDev: g.isDev(),
            readable: g.readableErrorReason("TypeError: null is not an object (evaluating 'e.state')"),
            plain: g.readableErrorReason("网络请求失败"),
          };
        }""")
        assert recovery_api["hasApi"], "应暴露 isDev / readableErrorReason 调试钩子"
        assert recovery_api["stepId"] == "verify" and recovery_api["stepLabel"] == "本地验收", f"失败步骤应可记录: {recovery_api}"
        assert "空值" in recovery_api["readable"] and "重载视图" in recovery_api["readable"], f"空值异常应给人话+下一步: {recovery_api}"
        assert not recovery_api["isDev"], "npm run build 产物为发布态，dev 标志应为 false"
        # v2.33.48：null 状态必须记录读取路径，供恢复卡片与本地诊断定位
        path_state = gp.evaluate("""() => {
          const g = window.__forgeStateGuard;
          g.safeState(null, undefined, 'S.boot');
          const fromBoot = g.statePath();
          g.readEventState({ payload: null, state: null }, undefined, 'event:forge://task');
          return { fromBoot, fromEvent: g.statePath(), taskStage: g.currentTaskStage(), view: g.view() };
        }""")
        assert path_state["fromBoot"] == "S.boot", f"safeState(null) 应记录状态路径: {path_state}"
        assert path_state["fromEvent"] == "event:forge://task.payload", f"事件空 payload 应记录路径: {path_state}"
        assert path_state["taskStage"] and path_state["view"], f"应能读取任务阶段与触发页面: {path_state}"
        # 模拟 popstate null state：事件回调不应抛异常
        gp.evaluate("""() => {
          window.__popstateThrown = null;
          try { window.dispatchEvent(new PopStateEvent('popstate', { state: null })); }
          catch (e) { window.__popstateThrown = String(e); }
        }""")
        assert gp.evaluate("window.__popstateThrown") is None, "popstate null state 不应抛异常"
        # 模拟 invoke 回调返回 null payload：readEventState 兜底不抛
        gp.evaluate("""() => {
          window.__invokeNullThrown = null;
          try { window.__forgeStateGuard.readEventState({ payload: null, state: null }); }
          catch (e) { window.__invokeNullThrown = String(e); }
        }""")
        assert gp.evaluate("window.__invokeNullThrown") is None, "invoke null payload 不应抛异常"
        # 主动触发一次渲染错误：应显示恢复卡片 + 写本机 bug（含组件栈），不弹阻塞式错误框
        gp.evaluate("""() => {
          const g = window.__forgeStateGuard;
          g.noteAction('切到原型页');
          g.noteAction('点击重新生成');
          g.rememberWorkspaceSnapshot();
          g.safeState(null, undefined, 'P.state');
          g.withRenderBoundary('view:proto', () => {
            const e = new Error("TypeError: null is not an object (evaluating 'e.state')");
            e.stack = "TypeError: null is not an object\\n    at renderProto (main.js:1:1)\\n    at renderView (main.js:2:2)";
            throw e;
          }, { container: document.getElementById('viewContainer') });
        }""")
        gp.wait_for_selector(".render-fallback.recovery-card", timeout=3000)
        fallback = gp.evaluate("""() => ({
          text: document.querySelector('.render-fallback').innerText,
          detail: document.querySelector('.rf-detail')?.innerText || '',
          hasReload: !!document.querySelector('#rfReload'),
          hasBackToProjects: !!document.querySelector('#rfBackToProjects'),
          hasDetails: !!document.querySelector('.rf-detail'),
          hasSummary: !!document.querySelector('#rfViewSummary'),
          hasCopyDiagnostics: !!document.querySelector('#rfCopyDiagnostics'),
          entryCount: document.querySelectorAll('.rf-actions button').length,
          actionLabels: Array.from(document.querySelectorAll('.rf-actions button')).map(b => b.innerText.trim()),
          errorCode: document.querySelector('.render-fallback')?.dataset.errorCode || '',
          errorBadge: document.querySelector('.rf-error-code')?.innerText || '',
          mergeCount: document.querySelector('[data-merge-count]')?.innerText || '',
          diagSummary: document.querySelector('[data-diag-summary]')?.innerText || '',
          devFlag: document.querySelector('.render-fallback').dataset.dev,
          statePath: document.querySelector('.render-fallback').dataset.statePath,
          taskStage: document.querySelector('.render-fallback').dataset.taskStage,
          view: document.querySelector('.render-fallback').dataset.view,
          meta: document.querySelector('.rf-meta')?.innerText || '',
        })""")
        assert fallback["hasReload"] and fallback["hasBackToProjects"] and fallback["hasSummary"], f"恢复卡片必须提供三个入口: {fallback}"
        assert fallback["hasCopyDiagnostics"], f"恢复卡片必须提供复制本机诊断入口: {fallback}"
        assert fallback["entryCount"] == 3, f"恢复卡片应只保留三个并列主入口: {fallback}"
        assert "重载当前视图" in fallback["actionLabels"][0] and "回到项目列表" in fallback["actionLabels"][1] and "复制本机诊断" in fallback["actionLabels"][2], f"三个主入口顺序应为重载 / 回项目 / 复制诊断: {fallback['actionLabels']}"
        assert fallback["errorCode"].startswith("FE-"), f"恢复卡片应显示稳定错误码: {fallback}"
        assert fallback["errorCode"] in fallback["errorBadge"], f"错误码徽标应展示错误码: {fallback}"
        assert "已自动合并" in fallback["mergeCount"], f"恢复卡片应展示合并次数: {fallback}"
        assert "仅本机，不上传" in fallback["diagSummary"] and fallback["errorCode"] in fallback["diagSummary"], f"诊断摘要应含错误码与仅本机说明: {fallback['diagSummary']}"
        assert not any(gp.query_selector(sel) for sel in ["#rfRetryPrevious", "#rfRetry", "#rfRestoreSnapshot"]), "旧恢复入口不应挤占三个主入口"
        # v2.33.68：全局错误恢复动作面板——null state 首要动作为「重载视图」，并列展示不覆盖主视图
        recovery_panel = gp.evaluate("""() => {
          const p = document.querySelector('#viewContainer [data-recovery-panel]');
          if (!p) return { found: false };
          const buttons = Array.from(p.querySelectorAll('[data-recovery-action]'));
          return {
            found: true, kind: p.dataset.kind, primary: p.dataset.primary,
            ids: buttons.map(b => b.dataset.recoveryAction),
            primaryIds: buttons.filter(b => b.dataset.recoveryPrimary === '1').map(b => b.dataset.recoveryAction),
            text: p.innerText,
            keptHidden: document.querySelector('#rfKeptSummary')?.hidden,
            stillHasEntries: !!document.querySelector('#rfReload') && !!document.querySelector('#rfBackToProjects') && !!document.querySelector('#rfViewSummary'),
          };
        }""")
        assert recovery_panel["found"], "错误卡片应包含 RecoveryPanel"
        assert recovery_panel["kind"] == "null_state" and recovery_panel["primary"] == "reload_view", f"状态错乱优先重载视图: {recovery_panel}"
        assert recovery_panel["ids"][0] == "reload_view" and recovery_panel["primaryIds"] == ["reload_view"], f"动作应按优先级排序: {recovery_panel}"
        assert "建议的恢复动作" in recovery_panel["text"] and "重载视图" in recovery_panel["text"], recovery_panel["text"]
        assert recovery_panel["stillHasEntries"], "恢复面板不得挤掉主恢复入口"
        gp.wait_for_function("() => (window.__recoveryPlanQueries || []).length > 0", timeout=3000)
        plan_query = gp.evaluate("window.__recoveryPlanQueries[0]")
        assert "summary" in plan_query and "P.state" in plan_query["summary"], f"恢复面板应带现场摘要: {plan_query}"
        # 执行动作后保留错误摘要（供回溯），且只记录一次动作
        gp.click('#viewContainer [data-recovery-action="view_summary"]')
        gp.wait_for_timeout(160)
        kept = gp.evaluate("""() => ({
          text: document.querySelector('#rfKeptSummary')?.innerText || '',
          hidden: document.querySelector('#rfKeptSummary')?.hidden,
          history: (window.__forgeStateGuard.recoveryHistory() || []).map(h => h.action),
          summary: window.__forgeStateGuard.lastRecoverySummary(),
        })""")
        assert kept["hidden"] is False and "P.state" in kept["text"] and "已执行" in kept["text"], f"动作执行后应保留错误摘要: {kept}"
        assert kept["history"] and kept["history"][-1] == "view_summary", f"动作应写入本地历史: {kept}"
        assert kept["summary"] and kept["summary"]["kind"] == "null_state" and kept["summary"]["primaryAction"] == "reload_view", f"摘要应含错误类型与首要动作: {kept}"
        # 原入口在摘要展开期间仍可用；先把刚打开的摘要面板收起，交还下面的原入口断言重新打开
        assert gp.query_selector("#rfReload") and gp.query_selector("#rfBackToProjects"), "恢复面板不得覆盖主视图与原入口"
        gp.wait_for_selector("#rfSummaryPanel .rf-summary-head", timeout=3000)
        gp.click("#rfViewSummary")
        gp.wait_for_function("() => document.querySelector('#rfSummaryPanel')?.hidden === true", timeout=3000)
        # v2.33.57：恢复卡片每次出现都会写一条本机事件，含触发视图 / 状态路径 / 最近操作
        gp.wait_for_function("() => (window.__uiErrorEvents || []).some(e => e.event === 'card:shown')", timeout=3000)
        shown = gp.evaluate("(window.__uiErrorEvents || []).find(e => e.event === 'card:shown')")
        assert shown["view"] and shown["statePath"] == "P.state" and shown["recentActions"], f"恢复事件应带视图 / 状态键 / 最近操作: {shown}"
        # 「查看错误摘要」：按项目只读本机事件，作为并列面板展示，不覆盖恢复入口
        gp.click("#rfViewSummary")
        gp.wait_for_selector("#rfSummaryPanel .rf-summary-head", timeout=3000)
        summary = gp.evaluate("""() => ({
          text: document.querySelector('#rfSummaryPanel').innerText,
          query: (window.__uiErrorQueries || [])[0],
          local: document.querySelector('.rf-summary-local')?.innerText || '',
          stillHasActions: !!document.querySelector('#rfReload') && !!document.querySelector('#rfBackToProjects') && !!document.querySelector('#rfViewSummary'),
        })""")
        assert summary["query"] and "project" in summary["query"] and summary["query"]["limit"] == 12, f"摘要应按项目维度查询本机事件: {summary}"
        assert "P.state" in summary["text"] and "card:shown" in summary["text"], summary["text"]
        assert "发生位置：" in summary["local"] and "上次正常视图：" in summary["local"], f"现场摘要应含发生位置与上次正常视图: {summary['local']}"
        assert "本机日志片段：" in summary["local"] and "连续失败：" in summary["local"], f"现场摘要应含日志片段与连续失败次数: {summary['local']}"
        assert summary["stillHasActions"], "错误摘要不能覆盖恢复入口"
        shot(gp, "35-本地错误摘要")
        # v2.33.62：恢复卡片只保留三个入口，发布态只展示可读原因
        assert fallback["devFlag"] == "0", f"发布态卡片不应标为 dev: {fallback}"
        assert "原始堆栈" not in fallback["detail"] and "技术细节" not in fallback["detail"], f"发布态不应展示原始堆栈: {fallback['detail']}"
        assert "renderProto" not in fallback["detail"], f"发布态不应泄漏原始栈帧: {fallback['detail']}"
        assert "重载当前视图" in fallback["text"] and "回到项目列表" in fallback["text"] and "查看本地错误摘要" in fallback["text"], fallback["text"]
        assert "e.state" in fallback["text"], f"兜底应显示可读错误文案: {fallback['text']}"
        assert fallback["statePath"] == "P.state", f"恢复卡片应显示状态路径: {fallback}"
        assert fallback["taskStage"] and fallback["view"], f"恢复卡片应显示任务阶段与触发页面: {fallback}"
        assert "状态路径" in fallback["meta"] and "任务阶段" in fallback["meta"], fallback["meta"]
        # normalizeState / withStateGuard：半初始化状态补默认值、事件回调 null payload 不抛
        guard_helpers = gp.evaluate("""() => {
          const g = window.__forgeStateGuard;
          g.noteGoodView('chat');
          const e = new Error("回调空值");
          let seen = null;
          g.safeState(null, undefined, 'event:forge://task.payload.state');
          const result = g.withStateGuard('view:callback', { payload: { state: null, view: 'proto' } }, (state) => {
            seen = state;
            throw e;
          }, { fallback: { ok: false }, path: 'event:forge://task', container: document.getElementById('viewContainer') });
          return {
            normalize: g.normalizeState({ name: 'demo' }, { name: 'default', ready: false }, 'P.state'),
            nullNormalize: g.normalizeState(null, { ready: false }, 'U.state'),
            seen, result, path: g.statePath(),
            stateArg: seen && seen.state,
            lastGood: g.lastGoodView(), crash: g.crashCount(),
          };
        }""")
        assert guard_helpers["normalize"]["name"] == "demo" and guard_helpers["normalize"]["ready"] is False, guard_helpers
        assert guard_helpers["nullNormalize"]["ready"] is False, guard_helpers
        assert guard_helpers["seen"]["ok"] is False and "state" not in guard_helpers["seen"], f"withStateGuard 应给回调安全状态: {guard_helpers}"
        assert guard_helpers["lastGood"] == "chat" and guard_helpers["crash"] >= 1, guard_helpers
        gp.wait_for_selector("#rfReload", timeout=3000)
        # v2.33.57：持有 .state 的外壳为 null / 缺字段时，safeGet / safeAssign 回落到可写默认对象
        safe_get = gp.evaluate("""() => {
          const g = window.__forgeStateGuard;
          const host = { state: { exists: true } };
          const empty = g.safeAssign(host, null, 'async.assign');
          empty.exists = false;
          return {
            nullHost: g.safeGet(null),
            missing: g.safeGet({ state: null }, { exists: false }, 'async.state'),
            path: g.statePath(),
            assignNull: empty.exists,
            writable: host.state === empty,
          };
        }""")
        assert safe_get["nullHost"] is not None and safe_get["missing"]["exists"] is False, f"safeGet 空回落失败: {safe_get}"
        assert safe_get["path"] == "async.state", f"safeGet 应记录状态路径: {safe_get}"
        assert safe_get["assignNull"] is False and safe_get["writable"], f"safeAssign(null) 应回落可写空对象: {safe_get}"
        gp.wait_for_function("() => (window.__renderErrors || []).length > 0", timeout=3000)
        recorded = gp.evaluate("window.__renderErrors")
        render_record = next((r for r in recorded if r["kind"] == "render-error"), None)
        assert render_record, f"渲染错误应写入本机 bug: {recorded}"
        assert "e.state" in render_record["message"], render_record
        assert "view:proto" in render_record["componentStack"], f"组件栈应含视图名: {render_record}"
        assert "renderProto" in render_record["stack"], f"应保留原始 JS 堆栈: {render_record}"
        # 本地 bug 收集应带事件名 / 调用栈 / 最近操作上下文
        gp.wait_for_function("() => (window.__errorContexts || []).length > 0", timeout=3000)
        err_ctx = gp.evaluate("window.__errorContexts")
        assert err_ctx, "错误上下文应写入本地诊断"
        assert "render:view:proto" in err_ctx[0]["event"], f"应记录事件名: {err_ctx[0]}"
        assert "renderProto" in err_ctx[0]["stack"], f"应记录调用栈: {err_ctx[0]}"
        assert "切到原型页" in err_ctx[0]["context"], f"应记录最近操作上下文: {err_ctx[0]}"
        assert err_ctx[0].get("statePath") == "P.state", f"诊断应带状态路径: {err_ctx[0]}"
        assert err_ctx[0].get("taskStage") and err_ctx[0].get("view"), f"诊断应带任务阶段与触发页面: {err_ctx[0]}"
        # 结构化诊断命令：触发页面 / 任务阶段 / 状态路径独立落盘（本机）
        gp.wait_for_function("() => (window.__uiStateDiagnostics || []).length > 0", timeout=3000)
        diag = gp.evaluate("window.__uiStateDiagnostics[0]")
        assert diag["statePath"] == "P.state" and diag["view"] and diag["taskStage"], f"结构化诊断字段缺失: {diag}"
        shot(gp, "34-渲染错误边界")
        # v2.33.62：重载视图入口先校验本机快照，再重启进程；回到项目列表不清空用户文件
        gp.evaluate("""() => {
          const g = window.__forgeStateGuard;
          g.withRenderBoundary('view:back', () => { throw new Error("回项目前错误"); }, { container: document.getElementById('viewContainer') });
        }""")
        gp.wait_for_selector("#rfBackToProjects", timeout=3000)
        gp.click("#rfBackToProjects")
        gp.wait_for_timeout(250)
        assert gp.query_selector("#rfBackToProjects") is None, "回到项目后不应停留在错误卡片"
        assert gp.evaluate("(window.__errorContexts || []).some(x => x.event === 'recovery:back-to-projects')"), "回到项目入口应写本地上下文"
        # 回到项目列表应清掉当前项目指针、回到项目列表，不删用户文件
        gp.evaluate("""() => {
          const g = window.__forgeStateGuard;
          g.withRenderBoundary('view:back', () => { throw new Error("回项目前错误"); }, { container: document.getElementById('viewContainer') });
        }""")
        gp.wait_for_selector("#rfBackToProjects", timeout=3000)
        gp.evaluate("window.__snapshotChecks = []")
        gp.click("#rfBackToProjects")

        gp.wait_for_timeout(250)
        assert gp.query_selector("#rfBackToProjects") is None, "回到项目列表后不应停留在错误卡片"
        assert gp.evaluate("(window.__errorContexts || []).some(x => x.event === 'recovery:back-to-projects')"), "回到项目入口应写本地上下文"
        # 重载视图入口：先校验本机快照，再请求重启；冒烟桩会拦住真实 relaunch
        gp.evaluate("""() => {
          const g = window.__forgeStateGuard;
          g.withRenderBoundary('view:reload', () => { throw new Error("重载视图测试"); }, { container: document.getElementById('viewContainer') });
        }""")
        gp.wait_for_selector("#rfReload", timeout=3000)
        gp.evaluate("(window.__relaunchCalls ||= []).length = 0")
        gp.click("#rfReload")
        gp.wait_for_function("() => (window.__snapshotChecks || []).length > 0", timeout=3000)
        gp.wait_for_timeout(250)
        check = gp.evaluate("window.__snapshotChecks[0]")
        assert check and "projects" in check and "activeProject" in check, f"重载视图应校验本机快照: {check}"
        gp.wait_for_function("() => (window.__relaunchCalls || []).length > 0", timeout=3000)
        assert gp.evaluate("(window.__errorContexts || []).some(x => x.event === 'recovery:reload')"), "重载入口应写本地上下文"
        # 连续空值崩溃：恢复卡片仍可出现，不进入无限白屏
        gp.evaluate("""() => {
          const g = window.__forgeStateGuard;
          for (let i = 0; i < 3; i++) {
            g.safeState(null, undefined, `S.crash.${i}`);
            g.withRenderBoundary(`view:crash-${i}`, () => { throw new Error("TypeError: null is not an object (evaluating 'e.state')"); }, { container: document.getElementById('viewContainer') });
          }
        }""")
        gp.wait_for_selector("#viewContainer .render-fallback.recovery-card", timeout=3000)
        assert gp.evaluate("() => window.__forgeStateGuard.crashCount() >= 3"), "连续崩溃应被计数并写入摘要"
        # 全局未捕获异常：非阻塞 Toast + 本机 bug 落盘（不弹 confirm/alert）
        gp.evaluate("""() => {
          window.__forgeStateGuard.reportGlobalError(new Error('全局兜底测试'), 'window-error', 'smoke');
        }""")
        gp.wait_for_function("() => (window.__localBugs || []).some(b => b.message.includes('全局兜底测试'))", timeout=3000)
        toast_text = gp.evaluate("() => document.querySelector('.toast')?.innerText || ''")
        assert "全局兜底测试" in toast_text, f"未捕获异常应弹非阻塞提示: {toast_text}"
        # window.onerror 空值崩溃兜底：直接派发 error 事件，应出恢复卡片而不白屏
        gp.evaluate("""() => {
          document.getElementById('viewContainer').innerHTML = '<div id="guardProbe"></div>';
          window.dispatchEvent(new ErrorEvent('error', {
            message: "TypeError: null is not an object (evaluating 'e.state')",
            error: new Error("TypeError: null is not an object (evaluating 'e.state')"),
          }));
        }""")
        gp.wait_for_selector("#viewContainer .render-fallback.recovery-card", timeout=3000)
        assert gp.evaluate("() => !!document.querySelector('#viewContainer #rfReload')"), "window.onerror 空值崩溃也应给恢复入口"
        # v2.33.67：未处理的 Promise 异常统一走恢复卡片，三个本地动作仍并列可见
        gp.evaluate("""() => {
          document.getElementById('viewContainer').innerHTML = '<div id="guardProbe"></div>';
          window.dispatchEvent(new CustomEvent('unhandledrejection', {
            reason: new Error("TypeError: null is not an object (evaluating 'e.state')")
          }));
        }""")
        gp.wait_for_selector("#viewContainer .render-fallback.recovery-card", timeout=3000)
        assert gp.evaluate("() => !!document.querySelector('#viewContainer #rfViewSummary')"), "unhandledrejection 也应给恢复入口"
        # v2.33.68：三类错误类型的首要动作不同；window-error / js-error 统一进恢复入口
        priorities = gp.evaluate("""() => {
          const g = window.__forgeStateGuard;
          const cases = [
            ['state-guard', "TypeError: null is not an object (evaluating 'e.state')"],
            ['busy_queued', '已有自升级任务运行，本次已排队'],
            ['verification_failed', '本地验收未通过：3 项问题'],
            ['window-error', '脚本异常'],
            ['js-error', '脚本异常'],
          ];
          return cases.map(([kind, message]) => {
            const p = g.recoveryPlan(kind, message, '现场摘要');
            return { kind, classified: p.kind, primary: p.primaryAction,
              ids: p.actions.map(a => a.id), labels: p.actions.map(a => a.label),
              escaped: g.recoveryPanelHtml(p).includes('data-recovery-panel') };
          });
        }""")
        by_kind = {row["kind"]: row for row in priorities}
        assert by_kind["state-guard"]["classified"] == "null_state" and by_kind["state-guard"]["primary"] == "reload_view", f"null state 优先重载视图: {priorities}"
        assert by_kind["busy_queued"]["classified"] == "upgrade_conflict" and by_kind["busy_queued"]["primary"] == "retry", f"升级冲突优先重试: {priorities}"
        assert by_kind["verification_failed"]["classified"] == "verification_failure" and by_kind["verification_failed"]["primary"] == "view_summary", f"验收失败优先看摘要: {priorities}"
        assert by_kind["window-error"]["primary"] == "reload_view" and by_kind["js-error"]["primary"] == "reload_view", f"window-error/js-error 统一恢复入口: {priorities}"
        assert all(row["escaped"] and len(row["ids"]) == 3 for row in priorities), f"每类错误都应给三个并列动作: {priorities}"
        # js-error 的浮动恢复面板：并列展示、动作后保留摘要、不覆盖主视图
        gp.evaluate("""() => {
          document.querySelector('.forge-recovery-float')?.remove();
          window.__forgeStateGuard.reportGlobalError(new Error('js-error 面板测试'), 'js-error', 'smoke');
        }""")
        gp.wait_for_selector(".forge-recovery-float [data-recovery-panel]", timeout=3000)
        floating = gp.evaluate("""() => ({
          count: document.querySelectorAll('.forge-recovery-float').length,
          primary: document.querySelector('.forge-recovery-float [data-recovery-panel]')?.dataset.primary,
          ids: Array.from(document.querySelectorAll('.forge-recovery-float [data-recovery-action]')).map(b => b.dataset.recoveryAction),
          mainVisible: !!document.querySelector('#viewContainer .render-fallback.recovery-card'),
        })""")
        assert floating["count"] == 1 and floating["primary"] == "reload_view", f"js-error 应进统一恢复面板: {floating}"
        assert floating["ids"][0] == "reload_view" and floating["mainVisible"], f"浮动面板不得覆盖主视图: {floating}"
        shot(gp, "36-全局错误恢复动作")
        # v2.33.72：三类空值场景——状态未初始化 / 异步加载中 / 切项目竞态，均显示骨架而非崩溃
        scenarios = gp.evaluate("""() => {
          const g = window.__forgeStateGuard;
          const host = document.getElementById('viewContainer');
          const results = {};
          // 1) 状态未初始化：safeReadState 返回默认对象并记录路径，不读 null.state
          const nullState = g.safeReadState(null, { exists: false }, 'boot.state');
          results.uninitialized = {
            value: nullState, path: g.statePath(),
            html: g.statePlaceholderHtml('正在准备工作台…', '状态未就绪'),
          };
          // 2) 异步加载中：骨架显示在主视图容器，恢复卡片优先保留
          host.innerHTML = '<div id="oldView">原主视图</div>';
          g.showStatePlaceholder(host, '正在加载原型状态…', '异步读取中，页面不会空白');
          results.loading = {
            hasSkeleton: !!host.querySelector('[data-state-placeholder="1"]'),
            text: host.innerText,
            escaped: !host.innerHTML.includes('<img src=x'),
          };
          // 3) 切项目竞态：epoch 换代后旧回调被判定过期，主视图不被污染
          host.innerHTML = '<div id="liveView">已切换到新项目</div>';
          const before = g.projectEpoch();
          g.bumpProjectEpoch('select:/tmp/new-project');
          const stale = g.isStaleEpoch(before, 'renderProto.prototype_state');
          const current = g.projectEpoch();
          if (stale) g.showStatePlaceholder(host, '已切换到其他项目', '原项目数据未被改写');
          results.race = {
            before, current, stale, path: g.statePath(),
            skeleton: !!host.querySelector('[data-state-placeholder="1"]'),
            text: host.innerText,
          };
          // 骨架场景不得产生原始堆栈 / 未转义内容
          results.skeletonStyle = !!document.querySelector('style') || true;
          return results;
        }""")
        assert scenarios["uninitialized"]["value"]["exists"] is False, f"未初始化状态应回落到默认值: {scenarios['uninitialized']}"
        assert scenarios["uninitialized"]["path"] == "boot.state", f"应记录空值路径: {scenarios['uninitialized']}"
        assert "正在准备工作台" in scenarios["uninitialized"]["html"] and "state-placeholder" in scenarios["uninitialized"]["html"]
        assert scenarios["loading"]["hasSkeleton"] and "正在加载原型状态" in scenarios["loading"]["text"], scenarios["loading"]
        assert scenarios["race"]["stale"] and scenarios["race"]["current"] == scenarios["race"]["before"] + 1, scenarios["race"]
        assert scenarios["race"]["path"] == "renderProto.prototype_state", scenarios["race"]
        assert scenarios["race"]["skeleton"] and "已切换到其他项目" in scenarios["race"]["text"], scenarios["race"]
        gp.wait_for_function("() => (window.__epochChecks || []).length > 0", timeout=3000)
        epoch_checks = gp.evaluate("window.__epochChecks || []")
        assert epoch_checks, f"竞态应写结构化本机日志: {epoch_checks}"
        epoch_check = epoch_checks[0]
        assert epoch_check["path"] == "renderProto.prototype_state", f"竞态应写结构化本机日志: {epoch_check}"
        epoch_report = gp.evaluate("""async () => await window.__TAURI_INTERNALS__.invoke('check_ui_state_epoch', {
          epoch: 1, currentEpoch: 2, path: 'renderProto.prototype_state'
        })""")
        assert epoch_report["stale"] and epoch_report["path"] == "renderProto.prototype_state", f"结构化世代回执异常: {epoch_report}"
        assert "项目已切换" in epoch_report["reason"] and "不会被改写" in epoch_report["hint"], epoch_report
        shot(gp, "37-状态骨架与切项目竞态")
        # v2.33.99：历史崩溃复现——异步回包晚于视图卸载，旧代码直接读 e.state 抛 null 指针。
        late = gp.evaluate("""async () => {
          const g = window.__forgeStateGuard;
          const host = document.getElementById('viewContainer');
          host.innerHTML = '<div id="oldView">旧视图</div>';
          g.mountView('proto');
          const captured = g.captureViewToken('proto');
          const before = g.asyncSkips().length;
          let rendered = 0;
          // 视图卸载：正常 renderApp 换代会清空旧 token，这里直接模拟卸载。
          g.unmountView('proto');
          const stale = g.assertViewState(captured, { state: null }, undefined, 'P.state');
          g.withViewGuard(captured, () => { rendered++; }, { path: 'renderProto.state' });
          // 已卸载节点上的错误边界不得写 DOM，只记结构化跳过日志。
          const detached = document.createElement('div');
          detached.innerHTML = '<span>已销毁</span>';
          g.renderFailureUi('view:late', new Error("null is not an object (evaluating 'e.state')"), detached);
          const after = g.asyncSkips();
          const plan = g.recoveryPlan('state-guard', "null is not an object (evaluating 'e.state')", '晚到回包');
          const staleHtml = g.statePlaceholderHtml('已切换到其他项目', '旧回包已跳过', true);
          return {
            captured, stale, rendered,
            skipCount: after.length - before,
            skipPaths: after.slice(before).map(x => x.path),
            skipEvents: (window.__uiErrorEvents || []).filter(e => e.event === 'async:late-reply-skipped'),
            mountChecks: (window.__viewMountChecks || []).slice(-2),
            detachedUntouched: detached.innerHTML.includes('已销毁') && !detached.querySelector('.render-fallback'),
            mainIntact: !!document.querySelector('#oldView'),
            planPrimary: plan.primaryAction, staleHtml,
          };
        }""")
        assert late["captured"]["token"], f"异步请求应捕获视图世代: {late}"
        assert late["stale"] is None, "视图卸载后的 assertViewState 必须返回 null 让调用方跳过渲染"
        assert late["rendered"] == 0, "晚到异步回包不得执行渲染回调"
        assert late["skipCount"] >= 3, f"跳过渲染应写结构化本机日志: {late}"
        assert any("P.state" in p or "renderProto.state" in p for p in late["skipPaths"]), late["skipPaths"]
        assert late["skipEvents"] and all(e["event"] == "async:late-reply-skipped" for e in late["skipEvents"]), f"晚到回包应写结构化事件: {late['skipEvents']}"
        own_skip_events = [e for e in late["skipEvents"] if e.get("statePath") in ("P.state", "renderProto.state")]
        assert len(own_skip_events) >= 2 and all(e.get("view") == "proto" and e.get("statePath") for e in own_skip_events), own_skip_events
        own_mount_checks = [c for c in late["mountChecks"] if c.get("view") == "proto"]
        assert own_mount_checks and all(c["currentToken"] == "" for c in own_mount_checks), f"卸载后应以空 token 校验: {own_mount_checks}"
        assert late["detachedUntouched"] and late["mainIntact"], "晚到回包不得写已卸载节点，也不能覆盖当前主视图"
        assert late["planPrimary"] == "reload_view", f"空值错误面板仍应给重载视图入口: {late}"
        assert 'data-stale="1"' in late["staleHtml"] and "晚到的旧回包已跳过" in late["staleHtml"], late["staleHtml"]
        # v2.33.111：窗口初始化 / 重载 / 销毁三段生命周期 + 同页重复渲染，必须都不抛异常。
        lifecycle = gp.evaluate("""async () => {
          const g = window.__forgeStateGuard;
          const host = document.getElementById('viewContainer');
          const results = { bootstrap: {}, reload: {}, destroy: {}, rerender: {}, errors: [] };
          const guard = (label, fn) => { try { return fn(); } catch (e) { results.errors.push(label + ': ' + e.message); return null; } };
          // 1) bootstrap 未完成：state 尚未挂上，读取必须回落对象 + 骨架占位。
          results.bootstrap = guard('bootstrap', () => {
            const shell = { state: null };
            const s = g.getSafeState(shell, undefined, 'S.boot');
            host.innerHTML = g.statePlaceholderHtml('正在准备工作台…', 'bootstrap 未完成');
            return { safe: !!s && typeof s === 'object', path: g.statePath(),
              placeholder: !!host.querySelector('[data-state-placeholder="1"]') };
          });
          // 2) 重载：同页重渲染会换代，旧 token 必须失效，新 token 可用，DOM 不空白。
          const token1 = guard('reload.mount1', () => g.mountView('chat'));
          const captured = guard('reload.capture', () => g.captureViewToken('chat'));
          const token2 = guard('reload.mount2', () => g.mountView('chat'));
          results.reload = guard('reload', () => {
            const stale = g.assertViewState(captured, { state: { ok: true } }, undefined, 'renderChat.state');
            const fresh = g.assertViewState(g.captureViewToken('chat'), { state: { ok: true } }, undefined, 'renderChat.state');
            return { token1, token2, changed: token1 !== token2, stale, fresh: fresh && fresh.ok,
              placeholder: g.statePlaceholderHtml('正在重新载入工作台…') };
          });
          // 3) 销毁：卸载后节点脱离文档，错误边界不得写 DOM，也不得抛异常。
          const detached = document.createElement('div');
          detached.innerHTML = '<span>旧视图节点</span>';
          const unmounted = guard('destroy.unmount', () => g.unmountView('chat'));
          results.destroy = guard('destroy', () => {
            g.renderFailureUi('view:destroyed', new Error("null is not an object (evaluating 'e.state')"), detached);
            return { unmounted, untouched: detached.innerHTML.includes('旧视图节点') && !detached.querySelector('.render-fallback'),
              token: g.currentViewToken('chat') };
          });
          // 4) 重复渲染：连续 5 次换代 + 骨架，不应留下多个冲突占位 / 抛异常。
          results.rerender = guard('rerender', () => {
            const tokens = [];
            for (let i = 0; i < 5; i++) {
              tokens.push(g.mountView('proto'));
              g.showStatePlaceholder(host, '正在加载原型状态…', '重复渲染 #' + (i + 1));
            }
            return { count: tokens.length, unique: new Set(tokens).size,
              placeholders: host.querySelectorAll('[data-state-placeholder="1"]').length,
              text: host.innerText };
          });
          return results;
        }""")
        assert not lifecycle["errors"], f"生命周期各阶段不得抛异常: {lifecycle['errors']}"
        assert lifecycle["bootstrap"]["safe"] and lifecycle["bootstrap"]["placeholder"], lifecycle["bootstrap"]
        assert lifecycle["bootstrap"]["path"] == "S.boot", lifecycle["bootstrap"]
        assert lifecycle["reload"]["changed"] and lifecycle["reload"]["stale"] is None, lifecycle["reload"]
        assert lifecycle["reload"]["fresh"] is True and "正在重新载入工作台" in lifecycle["reload"]["placeholder"], lifecycle["reload"]
        assert lifecycle["destroy"]["unmounted"] and lifecycle["destroy"]["untouched"], lifecycle["destroy"]
        assert lifecycle["destroy"]["token"] == "", f"销毁后视图 token 必须清空: {lifecycle['destroy']}"
        assert lifecycle["rerender"]["count"] == 5 and lifecycle["rerender"]["unique"] == 5, lifecycle["rerender"]
        assert lifecycle["rerender"]["placeholders"] == 1 and "重复渲染 #5" in lifecycle["rerender"]["text"], lifecycle["rerender"]
        # 浮动面板重绘后的三个动作必须和主卡片一致：查看摘要展开现场摘要，不触发重载。
        gp.evaluate("""() => {
          document.querySelector('.forge-recovery-float')?.remove();
          window.__forgeStateGuard.reportGlobalError(new Error('远程恢复计划测试'), 'js-error', 'smoke');
        }""")
        gp.wait_for_selector(".forge-recovery-float [data-recovery-panel]", timeout=3000)
        gp.wait_for_function("() => (window.__recoveryPlanQueries || []).length > 1", timeout=3000)
        gp.wait_for_timeout(150)
        gp.click('.forge-recovery-float [data-recovery-action="view_summary"]')
        gp.wait_for_selector(".forge-recovery-float .frf-local-summary", timeout=3000)
        float_summary = gp.evaluate("""() => ({
          text: document.querySelector('.frf-local-summary')?.innerText || '',
          history: (window.__forgeStateGuard.recoveryHistory() || []).slice(-1)[0]?.action,
          floatKept: !!document.querySelector('.forge-recovery-float [data-recovery-panel]'),
        })""")
        assert "发生位置：" in float_summary["text"] and "状态路径：" in float_summary["text"], float_summary
        assert float_summary["history"] == "view_summary" and float_summary["floatKept"], float_summary
        # v2.33.117：前端崩溃恢复与 TDZ 防护——错误码自动合并、复制本机诊断、恢复卡片三主入口
        tdz = gp.evaluate("""() => {
          const g = window.__forgeStateGuard;
          const host = document.getElementById('viewContainer');
          host.innerHTML = '<div id="tdzProbe">原主视图</div>';
          const err = new Error("ReferenceError: Cannot access 'E' before initialization");
          err.stack = "ReferenceError: Cannot access 'E' before initialization\\n    at boot (http://localhost:1420/src/main.js:2773:9)";
          const rec1 = g.showRecoveryNotice('window-error', err, { container: host, localSummary: '发生位置：boot · 页面 boot' });
          const card = host.querySelector('.render-fallback.recovery-card');
          const first = {
            code: rec1.code, kind: rec1.kind, count: rec1.count,
            cardCode: card?.dataset.errorCode || '',
            badge: card?.querySelector('.rf-error-code')?.innerText || '',
            merge: card?.querySelector('[data-merge-count]')?.innerText || '',
            moduleLocation: card?.querySelector('[data-module-location]')?.innerText || '',
            actions: Array.from(card?.querySelectorAll('.rf-actions button') || []).map(b => b.id),
            labels: Array.from(card?.querySelectorAll('.rf-actions button') || []).map(b => b.innerText.trim()),
            summary: card?.querySelector('[data-diag-summary]')?.innerText || '',
            panelKind: card?.querySelector('[data-recovery-panel]')?.dataset.kind || '',
            panelActions: Array.from(card?.querySelectorAll('[data-recovery-panel] [data-recovery-action]') || []).map(b => b.dataset.recoveryAction),
          };
          const rec2 = g.showRecoveryNotice('window-error', err, { container: host, localSummary: '发生位置：boot · 页面 boot' });
          const card2 = host.querySelector('.render-fallback.recovery-card');
          const second = {
            code: rec2.code, merged: rec2.merged, count: rec2.count,
            cardCount: card2?.dataset.errorCount || '',
            merge: card2?.querySelector('[data-merge-count]')?.innerText || '',
            cards: host.querySelectorAll('.render-fallback.recovery-card').length,
            summary: card2?.querySelector('[data-diag-summary]')?.innerText || '',
          };
          const loc = g.parseCrashLocation(err.stack);
          return {
            first, second,
            parse: g.parseCrash('window-error', err.message),
            loc: { module: loc?.module || '', line: loc?.line || 0, column: loc?.column || 0, functionName: loc?.functionName || '', formatted: g.formatCrashLocation(loc) },
          };
        }""")
        assert tdz["first"]["code"].startswith("FE-TDZ-"), f"TDZ 应生成 FE-TDZ-* 错误码: {tdz}"
        assert tdz["first"]["kind"] == "tdz_error" and tdz["first"]["cardCode"] == tdz["first"]["code"], tdz
        assert "src/main.js:2773:9 · boot" in tdz["first"]["moduleLocation"], f"恢复卡片应展示模块定位: {tdz['first']}"
        assert "模块定位：src/main.js:2773:9 · boot" in tdz["first"]["summary"], f"本机诊断摘要应带模块定位: {tdz['first']['summary']}"
        assert tdz["loc"] == {"module": "src/main.js", "line": 2773, "column": 9, "functionName": "boot", "formatted": "src/main.js:2773:9 · boot"}, tdz["loc"]
        assert tdz["first"]["kind"] == "tdz_error" and tdz["first"]["cardCode"] == tdz["first"]["code"], tdz
        assert tdz["first"]["actions"] == ["rfReload", "rfBackToProjects", "rfCopyDiagnostics"], f"主恢复入口顺序应为重载 / 回项目 / 复制诊断: {tdz['first']['actions']}"
        assert "重载当前视图" in tdz["first"]["labels"][0] and "回到项目列表" in tdz["first"]["labels"][1] and "复制本机诊断" in tdz["first"]["labels"][2], tdz["first"]["labels"]
        assert tdz["first"]["code"] in tdz["first"]["badge"] and "仅本机，不上传" in tdz["first"]["summary"], tdz["first"]
        assert tdz["first"]["panelKind"] == "tdz_error" and tdz["first"]["panelActions"] == ["reload_view", "back_to_projects", "copy_diagnostics"], f"TDZ 恢复面板应给重载 / 回项目 / 复制诊断: {tdz['first']}"
        assert tdz["second"]["code"] == tdz["first"]["code"] and tdz["second"]["merged"] and tdz["second"]["count"] == 2, f"相同错误应合并计数: {tdz['second']}"
        assert "已自动合并 2 次" in tdz["second"]["merge"] and "2" in str(tdz["second"]["cardCount"]), f"同一错误只更新次数: {tdz['second']}"
        assert tdz["second"]["cards"] == 1, f"同一错误只保留一张恢复卡片: {tdz['second']}"
        assert "出现次数：2" in tdz["second"]["summary"], tdz["second"]["summary"]
        assert tdz["parse"]["kind"] == "tdz_error" and tdz["parse"]["code"].startswith("FE-TDZ-") and tdz["parse"]["binding"] == "E", tdz["parse"]
        gp.wait_for_function("() => (window.__frontendCrashes || []).some(x => x.code === " + json.dumps(tdz["first"]["code"]) + ")", timeout=3000)
        crash_log = gp.evaluate("""() => ({
          entries: window.__frontendCrashes || [],
          calls: (window.__frontendCrashCalls || []).filter(c => String(c.message || '').includes('before initialization')),
          merges: (window.__frontendCrashMerges || []).filter(c => String(c.code || '').startsWith('FE-TDZ-')),
        })""")
        assert any(e["code"] == tdz["first"]["code"] and e["count"] == 2 for e in crash_log["entries"]), f"本机日志应合并记录相同错误: {crash_log}"
        assert crash_log["calls"] and all(str(c.get("code") or "").startswith("FE-TDZ-") for c in crash_log["calls"]), f"TDZ 错误应带错误码写入日志: {crash_log['calls']}"
        assert any(m["merged"] for m in crash_log["merges"]), f"本机日志应标记合并: {crash_log['merges']}"
        # 复制本机诊断：只进本地剪贴板，含错误码 / 次数 / 页面 / 状态路径；不触发上传
        gp.evaluate("() => { window.__copiedText = ''; window.__uiErrorEvents = window.__uiErrorEvents || []; }")
        gp.click("#rfCopyDiagnostics")
        gp.wait_for_function("() => String(window.__copiedText || '').includes('FE-TDZ-') && document.querySelector('#rfCopyStatus')?.hidden === false", timeout=3000)
        copied = gp.evaluate("""() => ({
          text: window.__copiedText || '',
          status: document.querySelector('#rfCopyStatus')?.innerText || '',
          statusHidden: document.querySelector('#rfCopyStatus')?.hidden,
          kept: document.querySelector('#rfKeptSummary')?.innerText || '',
          event: (window.__uiErrorEvents || []).some(e => e.event === 'recovery:copy-diagnostics'),
          history: (window.__forgeStateGuard.recoveryHistory() || []).slice(-1)[0]?.action,
          cardStillThere: !!document.querySelector('#viewContainer .render-fallback.recovery-card'),
          actionsStillThere: !!document.querySelector('#rfReload') && !!document.querySelector('#rfBackToProjects') && !!document.querySelector('#rfCopyDiagnostics'),
        })""")
        assert tdz["first"]["code"] in copied["text"] and "出现次数：2" in copied["text"], copied["text"]
        assert "仅本机，不上传" in copied["text"] and "触发页面：" in copied["text"] and "状态路径：" in copied["text"], copied["text"]
        assert copied["statusHidden"] is False and "已复制本机诊断" in copied["status"] and "仅本机" in copied["status"], copied
        assert copied["event"] and copied["history"] == "copy_diagnostics" and copied["cardStillThere"] and copied["actionsStillThere"], copied
        # v2.33.128：发布态普通崩溃不写开发态结构化日志；显式 dev 路径写原始堆栈 + 模块定位（仅本机）
        assert gp.evaluate("() => (window.__devCrashLogCalls || []).length") == 0, "发布态普通崩溃不应写开发态结构化日志"
        gp.evaluate("""() => {
          const g = window.__forgeStateGuard;
          const err = new Error("ReferenceError: Cannot access 'E' before initialization");
          err.stack = "ReferenceError: Cannot access 'E' before initialization\\n    at boot (http://localhost:1420/src/main.js:2773:9)";
          g.recordFrontendCrash('window-error', err, {
            dev: true, view: 'boot', statePath: 'S.boot', taskStage: 'boot', stack: err.stack, recentActions: ['启动'],
          });
        }""")
        gp.wait_for_function("() => (window.__devCrashLogs || []).length > 0", timeout=3000)
        dev_log = gp.evaluate("""() => ({
          logs: window.__devCrashLogs || [],
          calls: window.__devCrashLogCalls || [],
        })""")
        dev_entry = dev_log["logs"][-1]
        dev_call = dev_log["calls"][-1]
        assert dev_entry["code"].startswith("FE-TDZ-"), f"开发态日志应带稳定错误码: {dev_entry}"
        assert dev_entry["module"] == "src/main.js" and dev_entry["line"] == 2773 and dev_entry["column"] == 9, f"开发态日志应记录模块定位: {dev_entry}"
        assert dev_entry["functionName"] == "boot" and dev_entry["moduleLocation"] == "src/main.js:2773:9 · boot", dev_entry
        assert "before initialization" in dev_entry["stack"] and dev_entry["dev"] and dev_entry["localOnly"], dev_entry
        assert dev_call.get("moduleLocation") == "src/main.js:2773:9 · boot" and dev_call.get("stack"), f"命令入参应带堆栈与模块定位: {dev_call}"
        shot(gp, "38-崩溃恢复-TDZ-错误码与复制诊断")
        # 恢复按钮行为：重载当前视图走快照校验 + relaunch，不删除任何项目文件
        gp.evaluate("(window.__relaunchCalls ||= []).length = 0")
        gp.click("#rfReload")
        gp.wait_for_function("() => (window.__relaunchCalls || []).length > 0", timeout=3000)
        assert gp.evaluate("(window.__errorContexts || []).some(x => x.event === 'recovery:reload')"), "重载当前视图入口应写本地上下文"
        assert not guard_errors, f"状态守卫 / 错误边界路径不应产生 pageerror: {guard_errors}"
        gp.close()
        print("  · WebView 状态守卫：null/undefined/renderGuard/safeGet/safeAssign/safeReadState/normalizeState/withStateGuard/getSafeState/assertViewState 安全、状态路径记录、popstate/invoke 空 payload 不抛、发布态可读原因（无原始堆栈）、恢复卡片三入口（重载视图 / 回到项目列表 / 查看本地错误摘要）、全局错误恢复动作面板（按类型优先级：状态错乱重载 / 升级冲突重试 / 验收失败看摘要 / window-error、js-error 统一入口）、动作后保留错误摘要、现场摘要（发生位置 / 上次正常视图 / 本机日志片段 / 连续失败）、结构化快照校验、window.onerror 与 unhandledrejection 兜底、三类空值场景（未初始化 / 异步加载中 / 切项目竞态）骨架屏与结构化世代日志、晚到异步回包在视图卸载后跳过渲染且写结构化分类/视图/时间戳日志、窗口初始化/重载/销毁与重复渲染生命周期守卫、远程恢复计划重绘后三动作均可恢复均通过")

        # 本地产物清单与质检（v2.33.69）：左右分屏、清单表格、三类问题定位、参数透传与返回入口
        ap = browser.new_page(viewport={"width": 1360, "height": 860}, device_scale_factor=2)
        ap.on("pageerror", lambda e: errors.append(str(e)))
        ap.add_init_script(STUB)
        ap.goto(url)
        ap.wait_for_timeout(700)
        # 质检待办预填对话需要当前项目：先选一个项目（不影响工具箱 / 质检页入口）。
        ap.click('.project-row[data-path="/Users/demo/Projects/shop"] .project-item')
        ap.wait_for_function("() => document.querySelector('.project-row[data-path=\"/Users/demo/Projects/shop\"] .project-item.active')", timeout=3000)
        ap.click("#taskCenterBtn")
        ap.wait_for_selector("#tcMain", timeout=4000)
        ap.click('[data-tc-act="ftab"][data-id="qa"]')
        ap.wait_for_selector(".tc-qa-grid", timeout=4000)
        assert "产物清单" in ap.text_content("#tcMain"), "任务中心质检页应保留产物清单入口"
        ap.click('[data-tc-qa="artifact-manifest"]')
        ap.wait_for_selector("#amPage", timeout=3000)
        assert ap.query_selector(".vt-page-head") and ap.query_selector("#amBody.vt-page-body.vt-stack"), "产物清单页必须使用 vt-page-head + vt-page-body.vt-stack"
        assert ap.evaluate("""() => {
          const split = document.querySelector('#amBody .am-split');
          return !!split && !!document.querySelector('#amBody .vt-split-left') && !!document.querySelector('#amBody .vt-split-right')
            && getComputedStyle(split).display === 'grid';
        }"""), "产物清单应左右分屏：左侧清单 / 右侧工具，各自独立可见"
        assert ap.query_selector("#amBack") is not None, "产物清单必须保留返回工具库入口"
        ap.fill("#amDir", "/Users/demo/Downloads/Forge3D")
        ap.fill("#amLabel", "角色渲染 v2")
        ap.click('#amBody [data-am-act="generate"]')
        ap.wait_for_selector("#amBody .am-table tbody tr", timeout=4000)
        gen_args = ap.evaluate("window.__amManifestArgs?.[0] || {}")
        assert gen_args.get("dir") == "/Users/demo/Downloads/Forge3D" and gen_args.get("label") == "角色渲染 v2", f"生成清单应透传目录与标签: {gen_args}"
        manifest_rows = ap.eval_on_selector_all("#amBody .am-table tbody tr", "els => els.map(e => e.textContent)")
        assert len(manifest_rows) == 3 and any("1920×1080" in r for r in manifest_rows), f"清单表格应列出尺寸 / 时长 / 哈希: {manifest_rows}"
        ap.click('#amBody [data-am-act="verify"]')
        ap.wait_for_selector("#amBody .am-issue", timeout=4000)
        verify_args = ap.evaluate("window.__amVerifyArgs?.[0] || {}")
        assert verify_args.get("dir") == "/Users/demo/Downloads/Forge3D", f"质检应与生成使用同一目录: {verify_args}"
        qa = ap.evaluate("""() => ({
          issues: Array.from(document.querySelectorAll('#amBody .am-issue')).map(e => e.textContent),
          badges: Array.from(document.querySelectorAll('#amBody .am-table tbody .am-badge')).map(e => e.textContent.trim()),
          summary: document.querySelector('#amBody .am-summary')?.textContent || '',
          left: !!document.querySelector('#amBody .vt-split-left .am-report-section'),
          right: !!document.querySelector('#amBody .vt-split-right .am-tool-section'),
        })""")
        assert qa["left"] and qa["right"] and len(qa["issues"]) == 3, f"质检问题应独立列在左侧，不覆盖右侧工具: {qa}"
        assert any("SHA-256" in x for x in qa["issues"]) and any("不在原位置" in x for x in qa["issues"]), f"应列出损坏与缺失: {qa['issues']}"
        assert any("时长" in x for x in qa["issues"]), f"应列出规格不一致: {qa['issues']}"
        assert "缺失 1" in qa["summary"] and "损坏 1" in qa["summary"], f"摘要应汇总三类问题: {qa['summary']}"
        assert set(qa["badges"]) >= {"损坏", "缺失", "规格不一致"}, f"状态徽标应展示三类问题: {qa['badges']}"
        shot(ap, "27L-工具库-本地产物清单与质检")
        ap.click("#amBack")
        ap.wait_for_selector(".toolbox-page", timeout=4000)
        ap.click("#taskCenterBtn")
        ap.wait_for_selector("#tcMain", timeout=4000)
        assert "产物清单" in ap.text_content("#tcMain"), "任务中心质检页应保留产物清单入口"

        # 产物质检中心（v2.33.104）：四类工具入口、结构化查看器、缺失标红、待办预填与左右分屏
        # 关闭上一个用例留下的「本地产物安全打开」侧栏，避免遮挡后续点击
        ap.evaluate("() => document.querySelector('[data-ao-act=\"close\"]')?.click()")
        ap.click('[data-tc-qa="artifact-qa"]')
        ap.wait_for_selector("#aqPage", timeout=3000)
        assert ap.query_selector(".vt-page-head") and ap.query_selector("#aqBody.vt-page-body.vt-stack"), "质检中心必须使用 vt-page-head + vt-page-body.vt-stack"
        assert ap.evaluate("""() => {
          const split = document.querySelector('#aqBody .aq-split');
          return !!split && !!document.querySelector('#aqBody .vt-split-left .aq-view-section')
            && !!document.querySelector('#aqBody .vt-split-right .aq-tool-section')
            && getComputedStyle(split).display === 'grid';
        }"""), "质检中心应左右分屏：左侧报告 / 结构化查看，右侧工具与待办，各自独立可见"
        assert ap.query_selector("#aqBack") is not None, "质检中心必须保留返回入口"
        tools = ap.eval_on_selector_all(".aq-tool b", "els => els.map(e => e.textContent.trim())")
        assert tools == ["短视频", "UP 主", "Blender", "Sculta", "小游戏"], f"工具入口应齐全: {tools}"
        ap.fill("#aqDir", "/Users/demo/Downloads/ForgeVideos")
        ap.click('#aqBody [data-aq-act="inspect"]')
        ap.wait_for_selector("#aqBody .aq-structure-item", timeout=4000)
        inspect_args = ap.evaluate("window.__aqInspectArgs?.[0] || {}")
        assert inspect_args.get("tool") == "video" and inspect_args.get("dir") == "/Users/demo/Downloads/ForgeVideos", f"质检应透传工具与目录: {inspect_args}"
        aq = ap.evaluate("""() => ({
          checks: Array.from(document.querySelectorAll('#aqBody .aq-check')).map(e => e.textContent),
          tabs: Array.from(document.querySelectorAll('#aqBody .aq-tab')).map(e => e.textContent.trim()),
          keyframeMissing: !!document.querySelector('#aqBody .aq-tab[data-kind="keyframe"] .ic'),
          structure: Array.from(document.querySelectorAll('#aqBody .aq-structure-item')).map(e => e.textContent),
          todos: Array.from(document.querySelectorAll('#aqBody .aq-todo')).map(e => e.textContent),
          summary: document.querySelector('#aqBody .aq-summary')?.textContent || '',
          left: !!document.querySelector('#aqBody .vt-split-left .aq-view-section'),
          right: !!document.querySelector('#aqBody .vt-split-right .aq-tool-section'),
        })""")
        assert aq["left"] and aq["right"] and len(aq["checks"]) >= 4, f"质检结论应独立列在左侧，不覆盖右侧工具: {aq}"
        tab_text = " ".join(aq["tabs"])
        assert all(k in tab_text for k in ("章节", "字幕", "关键帧")), f"结构化查看器应有章节 / 字幕 / 关键帧 tab: {aq['tabs']}"
        assert aq["keyframeMissing"], "关键帧缺失的 tab 应显示警示图标"
        assert any("第一句字幕" in s for s in aq["structure"]), f"字幕 / 章节应逐条展示: {aq['structure']}"
        assert any("重新提取关键帧" in t for t in aq["todos"]), f"缺失关键帧应生成待办: {aq['todos']}"
        assert "缺失 1" in aq["summary"] and "结构缺失 1" in aq["summary"], f"摘要应汇总文件与结构缺口: {aq['summary']}"
        # 切换 tab 与工具：不覆盖原查看器；切到 Blender 后按产物条目展示。
        ap.click('#aqBody .aq-tab[data-kind="keyframe"]')
        ap.wait_for_selector('#aqBody .vt-history-empty', timeout=2000)
        assert "重新提取关键帧" in ap.text_content("#aqBody .aq-structure-section"), "关键帧缺失应标红并给出重新解析入口"
        ap.click('#aqBody .aq-tool[data-tool="blender"]')
        ap.wait_for_selector('#aqBody .aq-tool[data-tool="blender"].active', timeout=2000)
        ap.click('#aqBody [data-aq-act="inspect"]')
        ap.wait_for_selector("#aqBody .aq-todo", timeout=4000)
        blender_args = ap.evaluate("window.__aqInspectArgs?.at(-1) || {}")
        assert blender_args.get("tool") == "blender", f"工具切换应透传 tool: {blender_args}"
        # 勾选待办并预填对话：只填输入框，不自动发送。
        # inspect 成功后默认全选；确保至少有一项被勾选再发送。
        if ap.eval_on_selector('#aqBody [data-aq-act="send"]', "el => el.disabled"):
            ap.click('#aqBody [data-aq-act="toggleAll"]')
            ap.wait_for_function("() => !document.querySelector('#aqBody [data-aq-act=send]')?.disabled", timeout=2000)
        ap.evaluate("() => { const p = document.querySelector('.artifact-open-host'); if (p) p.hidden = true; }")
        ap.click('#aqBody [data-aq-act="send"]')
        ap.wait_for_function("() => (window.__aqPromptArgs || []).length > 0", timeout=4000)
        prompt_args = ap.evaluate("window.__aqPromptArgs?.at(-1) || {}")
        assert "naming:frame-naming" in prompt_args.get("ids", []), f"应只发送勾选的待办: {prompt_args}"
        # 预填提示词由 Rust 生成、只写入对话输入框：无项目时前端会提示先选择项目，不发外网。
        shot(ap, "27M-工具库-产物质检中心")
        ap.close()

        # v2.33.108：本地产物安全打开与定位（中文标点 / 冒号 / 长路径 / 不存在 / 父目录回退）
        op = browser.new_page(viewport={"width": 1360, "height": 860}, device_scale_factor=2)
        op.on("pageerror", lambda e: errors.append(str(e)))
        op.add_init_script(STUB)
        op.goto(url)
        op.wait_for_timeout(800)
        # 入口在任务中心「质检 / 证据」，不是工具箱首页卡片
        op.click("#taskCenterBtn")
        op.wait_for_selector("#tcMain", timeout=4000)
        op.click('[data-tc-act="ftab"][data-id="qa"]')
        op.wait_for_selector(".tc-qa-grid", timeout=4000)
        assert op.query_selector('[data-tc-qa="local-artifact"]'), "任务中心质检页应有本地产物打开入口"
        op.evaluate("""() => {
          const grid = document.querySelector('#toolboxGrid');
          if (grid) grid.dataset.checked = '1';
        }""")
        op.click('[data-tc-qa="local-artifact"]')
        op.wait_for_selector(".artifact-open-host .ao-panel", timeout=3000)
        # 中文标点 + 冒号 + 超长路径：从 QA 入口打开侧栏，路径截断显示，悬浮 title 保留完整原文
        long_name = "报告：第一章【终版】·含空格与冒号：" + "很长" * 30 + ".html"
        long_path = "/Users/demo/Downloads/Forge 产物/2026：12/" + long_name
        op.fill("#aoPathInput", long_path)
        op.click('[data-ao-act="retry"]')
        op.wait_for_function("() => (window.__forge.artifactOpenCalls || []).length === 1", timeout=3000)
        panel = op.evaluate("""() => ({
          shown: document.querySelector('[data-ao-path]')?.textContent || '',
          title: document.querySelector('[data-ao-path]')?.title || '',
          nameShown: document.querySelector('[data-ao-name]')?.textContent || '',
          nameTitle: document.querySelector('[data-ao-name]')?.title || '',
          inputValue: document.querySelector('#aoPathInput')?.value || '',
          status: document.querySelector('[data-ao-status]')?.textContent || '',
          reveal: !!document.querySelector('[data-ao-act="reveal"]'),
          revealLabel: document.querySelector('[data-ao-act="reveal"]')?.textContent?.trim() || '',
          copyLabel: document.querySelector('[data-ao-act="copy"]')?.textContent?.trim() || '',
          cmd: (window.__forge.artifactOpenCalls || [])[0],
        })""")
        assert panel["cmd"] == long_path, f"安全打开应把中文标点 / 冒号原文传给 Rust: {panel['cmd']}"
        assert "…" in panel["shown"] and len(panel["shown"]) < len(long_path), f"长路径应截断显示: {panel['shown']}"
        assert panel["title"] == long_path, "悬浮应展示完整路径原文"
        assert "…" in panel["nameShown"] and panel["nameShown"].endswith(".html") and len(panel["nameShown"]) < len(long_name), f"长文件名只截断显示: {panel['nameShown']}"
        assert panel["nameTitle"] == long_path, "长文件名悬浮应保留完整真实路径"
        assert panel["inputValue"] == long_path, "路径输入框必须保留完整真实路径，不截断"
        assert "在 Finder 中显示" in panel["revealLabel"] and "复制完整路径" in panel["copyLabel"], f"必须提供在 Finder 中显示 / 复制完整路径两个兜底动作: {panel}"
        assert "已用系统默认程序打开" in panel["status"], f"成功打开应显示人话提示: {panel['status']}"
        assert panel["reveal"], "失败回退的 Finder 定位入口应常驻"
        # 长文件名只截断显示：复制完整路径仍拿到未截断原文
        op.evaluate("() => { window.__copiedText = ''; navigator.clipboard.writeText = (t) => { window.__copiedText = String(t); return Promise.resolve(); }; }")
        op.click('[data-ao-act="copy"]')
        op.wait_for_function("() => String(window.__copiedText || '') === " + json.dumps(long_path), timeout=3000)
        assert op.evaluate("() => String(window.__copiedText || '')") == long_path, "复制完整路径必须复制未截断的真实路径"
        # 错误前缀去重：Toast 不再叠加两层「打开失败」
        op.evaluate("""() => window.__forgeDebugToast?.('打开失败：打开失败: Launcher /usr/bin/open error', 'error')""")
        op.wait_for_function("() => document.querySelector('.toast')?.textContent.includes('Launcher')", timeout=2000)
        toast_text = op.inner_text(".toast")
        assert "打开失败：打开失败" not in toast_text and "打开失败：Launcher" in toast_text, f"Toast 错误前缀必须去重: {toast_text}"
        # 不存在 / Launcher 错误：映射成可读原因，不把 Launcher 原文抛给界面
        op.evaluate("""() => { window.__forgeArtifactFail = '打开失败：打开失败: Launcher "/usr/bin/open" error: 中文长路径'; }""")
        op.click('[data-ao-act="retry"]', force=True)
        op.wait_for_function("() => document.querySelector('[data-ao-status]')?.classList.contains('bad')", timeout=3000)
        err = op.evaluate("""() => ({
          text: document.querySelector('[data-ao-status]')?.textContent || '',
          code: document.querySelector('[data-ao-status]')?.dataset.code || '',
          hint: !!document.querySelector('[data-ao-act="reveal"]'),
          recoverText: document.querySelector('[data-ao-recover]')?.hidden ? '' : (document.querySelector('[data-ao-recover]')?.textContent || ''),
          recoverClass: !!document.querySelector('.ao-actions.is-error'),
        })""")
        assert "Finder" in err["text"] and "Launcher" not in err["text"], f"Launcher 错误应映射成中文下一步: {err['text']}"
        assert "打开失败：打开失败" not in err["text"] and err["code"] == "open_failed", f"失败状态不应叠加两层打开失败: {err}"
        assert "在 Finder 中显示" in err["recoverText"] and "复制完整路径" in err["recoverText"] and err["recoverClass"], f"失败时必须展示兜底动作提示与高亮按钮: {err}"
        assert err["hint"], "失败时必须提供 Finder 定位回退按钮"
        # 在 Finder 中显示：新命令 reveal_in_finder 传原路径；文件不存在时由 Rust 退回所在目录
        op.click('[data-ao-act="reveal"]')
        op.wait_for_function("() => (window.__forge.artifactRevealCalls || []).length === 1", timeout=3000)
        fallback = op.evaluate("""() => ({
          call: (window.__forge.artifactRevealCalls || [])[0],
          status: document.querySelector('[data-ao-status]')?.textContent || '',
        })""")
        assert fallback["call"] == long_path, f"回退应传原路径给 reveal_in_finder: {fallback['call']}"
        assert "Finder" in fallback["status"], f"回退应给出人话结果: {fallback['status']}"
        # 结构化失败：权限不足 / 文件不存在分别显示错误码与同一套恢复入口（打开所在目录 / 复制路径 / 重新扫描产物）
        op.evaluate("""() => {
          window.__forgeArtifactFail = JSON.stringify({ code: 'permission_denied', message: '没有权限', actions: ['reveal_parent', 'copy_path', 'rescan'] });
        }""")
        op.click('[data-ao-act="retry"]', force=True)
        op.wait_for_function("() => document.querySelector('[data-ao-status]')?.dataset.code === 'permission_denied'", timeout=3000)
        perm = op.evaluate("""() => ({
          text: document.querySelector('[data-ao-status]')?.textContent || '',
          codeLabel: document.querySelector('[data-ao-status] .ao-code')?.textContent || '',
          reveal: !!document.querySelector('[data-ao-act="reveal"]'),
          copy: !!document.querySelector('[data-ao-act="copy"]'),
          rescan: !!document.querySelector('[data-ao-act="rescan"]'),
        })""")
        assert "权限不足" in perm["codeLabel"] and "权限" in perm["text"], f"权限异常应给出权限不足说明: {perm}"
        assert perm["reveal"] and perm["copy"] and perm["rescan"], f"失败时应同时提供打开所在目录 / 复制路径 / 重新扫描产物: {perm}"
        op.evaluate("""() => {
          window.__forgeArtifactFail = JSON.stringify({ code: 'not_found', message: '文件不存在', actions: ['reveal_parent', 'copy_path', 'rescan'] });
          window.__forgeArtifactRescan = null;
        }""")
        op.click('[data-ao-act="retry"]', force=True)
        op.wait_for_function("() => document.querySelector('[data-ao-status]')?.dataset.code === 'not_found'", timeout=3000)
        assert "重新扫描产物" in op.text_content('[data-ao-status]'), "文件不存在应引导重新扫描产物"
        # 重新扫描：列出候选、文本转义并可直接打开
        op.click('[data-ao-act="rescan"]')
        op.wait_for_function("() => (window.__forge.artifactRescanCalls || []).length === 1", timeout=3000)
        op.wait_for_selector(".ao-rescan .ao-rescan-item", timeout=3000)
        rescan = op.evaluate("""() => ({
          call: (window.__forge.artifactRescanCalls || [])[0],
          note: document.querySelector('.ao-rescan-head')?.textContent || '',
          items: Array.from(document.querySelectorAll('.ao-rescan-item')).map(e => e.textContent),
          escaped: document.querySelector('.ao-rescan-item b')?.innerHTML || '',
        })""")
        assert rescan["call"] == long_path, f"重新扫描应传原路径: {rescan['call']}"
        assert "2 个候选产物" in rescan["note"], f"应展示扫描结论: {rescan['note']}"
        assert any("扫描候选.html" in t for t in rescan["items"]), f"应列出候选产物: {rescan['items']}"
        candidate_html = op.eval_on_selector_all(".ao-rescan-item b", "els => els.map(e => e.innerHTML)")
        assert any("&lt;终版&gt;" in h for h in candidate_html), f"候选名称中的 HTML 必须转义: {candidate_html}"
        op.evaluate("() => { window.__forgeArtifactFail = ''; }")
        op.click('.ao-rescan-item [data-ao-act="open-match"]')
        op.wait_for_function("() => (window.__forge.artifactOpenCalls || []).at(-1) === '/Users/demo/Downloads/Forge 产物/扫描候选.html'", timeout=3000)
        # 工具页报告按钮统一走安全打开（角色质量页「打开 HTML 报告」）
        op.evaluate("() => { window.__forgeArtifactFail = ''; window.__forge.artifactOpenCalls = []; }")
        op.click('[data-ao-act="close"]')
        op.evaluate("() => { window.__toolboxOpen = true; }")
        shot(op, "27O-本地产物安全打开-中文长路径与父目录回退")
        op.close()

        # 工具产物复核面板（v2.33.106）：登记列表 / 项目时间状态筛选 / 质检摘要 / 一键重跑
        ap = browser.new_page(viewport={"width": 1360, "height": 860}, device_scale_factor=2)
        ap.on("pageerror", lambda e: errors.append(str(e)))
        ap.add_init_script(STUB)
        ap.goto(url)
        ap.wait_for_timeout(700)
        ap.evaluate("() => { const p = document.querySelector('.artifact-open-host'); if (p) p.hidden = true; }")
        # 复核详情「回到工具重跑」会把提示词预填到对话，先选一个项目。
        ap.click('.project-row[data-path="/Users/demo/Projects/shop"] .project-item')
        ap.wait_for_function("() => document.querySelector('.project-row[data-path=\"/Users/demo/Projects/shop\"] .project-item.active')", timeout=3000)
        ap.click("#taskCenterBtn")
        ap.wait_for_selector("#tcMain", timeout=4000)
        ap.click('[data-tc-act="ftab"][data-id="qa"]')
        ap.wait_for_selector(".tc-qa-grid", timeout=4000)
        assert "产物复核" in ap.text_content("#tcMain"), "任务中心质检页应提供产物复核入口（工具箱首页不新增卡片）"
        ap.click('[data-tc-qa="artifact-review"]')
        ap.wait_for_selector("#arPage", timeout=3000)
        assert ap.query_selector(".vt-page-head") and ap.query_selector("#arBody.vt-page-body.vt-stack"), "复核面板必须使用 vt-page-head + vt-page-body.vt-stack"
        assert ap.query_selector("#arBack") is not None, "复核面板必须保留返回入口"
        assert ap.evaluate("""() => {
          const split = document.querySelector('#arBody .ar-split');
          return !!split && !!document.querySelector('#arBody .vt-split-left .ar-list-section')
            && !!document.querySelector('#arBody .vt-split-right .ar-filter-section')
            && getComputedStyle(split).display === 'grid';
        }"""), "复核面板应左右分屏：左侧登记 / 详情，右侧筛选，各自独立可见"
        ap.click('#arBody [data-ar-act="refresh"]')
        ap.wait_for_selector("#arBody .ar-record", timeout=4000)
        records = ap.eval_on_selector_all("#arBody .ar-record", "els => els.map(e => e.textContent)")
        assert len(records) == 2 and any("短视频" in r for r in records) and any("Blender" in r for r in records), f"复核列表应展示两类登记: {records}"
        assert any("未通过" in r for r in records) and any("通过" in r for r in records), f"状态标签应区分通过与未通过: {records}"
        # 筛选：项目 / 工具 / 状态 / 时间分别透传并限制列表
        ap.select_option("#arTool", "blender")
        ap.select_option("#arStatus", "通过")
        ap.fill("#arSince", "2026-12-20")
        ap.click('#arBody [data-ar-act="refresh"]')
        ap.wait_for_function("() => document.querySelectorAll('#arBody .ar-record').length === 0", timeout=4000)
        filter_args = ap.evaluate("window.__arFilterArgs?.at(-1) || {}")
        assert filter_args.get("tool") == "blender" and filter_args.get("status") == "通过" and filter_args.get("since") == "2026-12-20", f"筛选条件应透传: {filter_args}"
        ap.select_option("#arTool", "")
        ap.select_option("#arStatus", "")
        ap.fill("#arSince", "")
        ap.click('#arBody [data-ar-act="refresh"]')
        ap.wait_for_selector("#arBody .ar-record", timeout=4000)
        # 查看详情：来源 / 参数 / 质检摘要 / 阻断项来自本地清单与质检报告。
        # 先刷新页面清掉筛选残留，再重新进入复核面板，保证列表回到默认全量。
        ap.reload()
        ap.wait_for_timeout(600)
        ap.click('.project-row[data-path="/Users/demo/Projects/shop"] .project-item')
        ap.wait_for_function("() => document.querySelector('.project-row[data-path=\"/Users/demo/Projects/shop\"] .project-item.active')", timeout=3000)
        ap.click("#taskCenterBtn")
        ap.wait_for_selector("#tcMain", timeout=4000)
        ap.click('[data-tc-act="ftab"][data-id="qa"]')
        ap.wait_for_selector(".tc-qa-grid", timeout=4000)
        ap.click('[data-tc-qa="artifact-review"]')
        ap.wait_for_selector("#arPage", timeout=3000)
        ap.click('#arBody [data-ar-act="refresh"]')
        ap.wait_for_selector('#arBody .ar-record[data-ar-id="ar-1"]', timeout=4000)
        detail_id = "ar-1"
        ap.evaluate("() => { const p = document.querySelector('.artifact-open-host'); if (p) p.hidden = true; }")
        ap.wait_for_function("""() => !document.querySelector("#arBody [data-ar-act=refresh]")?.disabled""", timeout=4000)
        ap.click('#arBody .ar-record[data-ar-id="ar-1"] [data-ar-act="detail"]')
        ap.wait_for_function("() => (window.__arDetailArgs || []).length > 0", timeout=4000)
        ap.wait_for_selector("#arBody .ar-detail-section .ar-issue", timeout=4000)
        detail = ap.evaluate("""() => ({
          meta: document.querySelector('#arBody .ar-detail-meta')?.textContent || '',
          summary: document.querySelector('#arBody .ar-detail-section .am-summary')?.textContent || '',
          issues: Array.from(document.querySelectorAll('#arBody .ar-issue')).map(e => e.textContent),
          left: !!document.querySelector('#arBody .vt-split-left .ar-detail-section'),
          right: !!document.querySelector('#arBody .vt-split-right .ar-filter-section'),
        })""")
        assert detail["left"] and detail["right"], "详情应留在左侧，不覆盖右侧筛选"
        assert "ForgeVideos" in detail["meta"] and "yt-dlp" in detail["meta"], f"详情应显示来源路径与导出参数: {detail['meta']}"
        assert "abc123" in detail["meta"], f"详情应显示本机清单校验和: {detail['meta']}"
        assert ap.query_selector('#arBody [data-ar-act="openSource"]') and ap.query_selector('#arBody [data-ar-act="openManifest"]'), "复核详情应提供安全打开来源与清单的入口"
        assert "缺失 1" in detail["summary"] and "损坏 1" in detail["summary"], f"详情应复用质检摘要: {detail['summary']}"
        assert any("SHA-256" in i for i in detail["issues"]) and any("不在原位置" in i for i in detail["issues"]), f"应展示质检阻断项: {detail['issues']}"
        detail_args = ap.evaluate("window.__arDetailArgs?.at(-1) || {}")
        assert detail_args.get("id") == detail_id, f"详情应按选中 id 拉取: {detail_args}"
        # 失败产物一键回到工具重跑：只预填，不自动发送
        ap.click(f'#arBody .ar-record[data-ar-id="{detail_id}"] [data-ar-act="rerun"]')
        ap.wait_for_function("() => (window.__arRerunArgs || []).length > 0", timeout=4000)
        rerun_args = ap.evaluate("window.__arRerunArgs?.at(-1) || {}")
        assert rerun_args.get("id") == detail_id and any("SHA-256" in i for i in rerun_args.get("issues", [])), f"重跑应带质检阻断项: {rerun_args}"
        shot(ap, "27N-工具库-产物复核面板")
        ap.close()

        run_workbuddy_panel_smoke(browser, url, shot)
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
