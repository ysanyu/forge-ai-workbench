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

  const PROJECT = {
    name: "示例商城", kind: "pc", frontend: "react", ui: "antd",
    backend: "node", database: "mysql",
    description: "桩数据：验证主界面渲染", session_id: "", created_at: "2026-12-01T10:00:00Z",
    path: "/Users/demo/Projects/shop", tapd_workspace_id: "", tapd_workspace_name: "",
    pinned: false,
  };

  function mock(cmd, args) {
    switch (cmd) {
      case "bootstrap":
        return {
          activeProject: null, lastProjectDir: null, defaultProjectDir: "/Users/demo/Projects",
          claudeBin: "/opt/homebrew/bin/claude", model: "claude-sonnet-4-6", claudeOk: true,
          tapdConfigured: false, tapdNick: "", tapdWorkspaceId: "", tapdWorkspaceName: "",
          tapdFilter: null, uiLanhuConfigured: false, uiCodesignConfigured: false,
          uiFigmaMode: "remote", theme: "light",
        };
      case "list_projects": return [PROJECT];
      // 首屏的「先装 Claude CLI」引导条依赖这条，返回 null 会直接抛错
      case "claude_status":
        return { installed: true, path: "/opt/homebrew/bin/claude", version: "2.0.14", installCmd: "" };

      // ---- 原型页 ----
      case "prototype_state":
        return {
          exists: true, sourceKind: "url", sourceLabel: "axhub.im/pro/352f658f0bfb8682",
          updatedAt: "12/10 16:46", previewPath: "prototype/index.html",
          replicaAt: "", durationMs: 12400, pageCount: 21,
        };
      case "read_prototype_html":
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

      // ---- UI 设计页 ----
      case "ui_state":
        return {
          hasAnalysis: true, hasReplica: false, kind: "lanhu", kindLabel: "蓝湖",
          link: "lanhuapp.com/web/#/item/project/stage?type=share", updatedAt: "12/10 16:03",
          analysisPath: "", replicaPath: "", durationMs: 32000,
        };
      case "ui_pages":
        return [
          { name: "首页", id: "sec-home", note: "375x812，顶部通栏 + 任务列表" },
          { name: "分类", id: "sec-cate", note: "375x812，二级导航 + 商品栅格" },
          { name: "详情页", id: "sec-detail", note: "375x812，图文详情 + 底部操作栏" },
          { name: "我的", id: "sec-mine", note: "375x812，资料卡 + 设置项" },
        ];
      case "ui_read_analysis": return "页面结构：顶部通栏 + 左侧三级导航 + 内容区卡片栅格。\n组件：按钮（主/次/文字三态）、输入框、标签、表格、空状态。\n配色：主色 #3a5bd9，错误色 #d93a3a，背景 #f4f6fa。\n落地建议：落到 Vue3 + 项目现有组件库，保留视觉层次但复用已有 Button/Input，不照搬蓝湖标注的绝对像素。";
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
      case "check_update":
        return {
          current: "1.0.3", latest: "1.0.4", has_update: true,
          url: "https://github.com/ysanyu/forge-ai-workbench/releases/tag/v1.0.4",
          asset_url: "https://example.invalid/Forge_1.0.4_aarch64.dmg",
          asset_name: "Forge_1.0.4_aarch64.dmg",
          notes: "## 新增\n\n- 原型页底部可以直接对话改原型，改动只落在 prototype 目录\n- 导入原型支持一句话生成骨架\n- UI 复刻页输出改成码字机效果，左右两栏各自独立滚动\n\n## 修复\n\n- 新建项目未绑定 TAPD 时会指向上一个项目\n- Axure 原型按真实页面清单解析\n",
          published_at: "2026-12-10T08:00:00Z", repo: "ysanyu/forge-ai-workbench",
        };
      case "open_external":
        (window.__forge.opened ||= []).push(args && args.url);
        return null;
      case "plugin:event|listen": {
        const cb = callbacks.get(args.handler);
        if (cb) (listeners[args.event] ||= []).push(cb);
        return nextId++;
      }
      case "plugin:event|unlisten": return null;
      default: return null;
    }
  }

  window.__forge = {
    listeners,
    // 模拟 Rust 侧 app.emit('forge://menu', id)
    emit(event, payload) {
      (listeners[event] || []).forEach((cb) => cb({ event, id: 1, payload }));
    },
  };

  window.__TAURI_INTERNALS__ = {
    callbacks,
    transformCallback(cb) {
      const id = nextId++;
      callbacks.set(id, cb);
      return id;
    },
    unregisterCallback(id) { callbacks.delete(id); },
    convertFileSrc: (p) => p,
    invoke: (cmd, args) => Promise.resolve(mock(cmd, args || {})).then((v) => {
      if (v === undefined || v === null) return null;
      // 深拷贝：前端会就地改返回对象，共用一份会串场
      return JSON.parse(JSON.stringify(v));
    }),
  };
})();
"""


def serve_dist():
    handler = partial(SimpleHTTPRequestHandler, directory=str(DIST))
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
        page.keyboard.press("Escape")
        page.evaluate("document.querySelector('.overlay')?.remove()")

        # 启动自动检查（boot 里 2.5s 后触发）——等到它弹出来
        try:
            page.wait_for_selector(".upd-overlay", timeout=6000)
            page.wait_for_timeout(300)
            shot(page, "03-自动更新弹窗")
            page.click("#updLater")
            page.wait_for_timeout(200)
        except Exception:
            print("  ! 自动更新弹窗没出现")

        # 从菜单触发手动检查，验证无新版时也弹（这里桩仍返回有新版，看的是入口通不通）
        page.evaluate("window.__forge.emit('forge://menu', 'check-update')")
        page.wait_for_timeout(800)
        shot(page, "04-菜单手动检查")
        page.keyboard.press("Escape")

        # 原型页：底部指令条 + iframe 预览
        page.click(".project-item")
        page.wait_for_timeout(700)
        page.click('.tab[data-tab="proto"]')
        page.wait_for_timeout(900)
        shot(page, "05-原型页-底部指令条")

        # UI 设计页：点一键复刻，停在写入过程中看码字机
        page.click('.tab[data-tab="ui"]')
        page.wait_for_timeout(700)
        shot(page, "06-UI页-分析")

        # 勾选区：清空后复刻按钮必须置灰（不能让人点了个空范围）
        page.click("#uiScopeNone")
        page.wait_for_timeout(250)
        disabled = page.eval_on_selector("#uiReplicate", "el => el.disabled")
        print(f"  · 清空范围后复刻按钮 disabled={disabled}")
        shot(page, "09-UI页-清空范围")
        page.click("#uiScopeAll")
        page.wait_for_timeout(250)

        page.click("#uiReplicate")
        page.wait_for_timeout(1800)
        shot(page, "07-UI页-码字机写入中")
        page.wait_for_timeout(1400)
        shot(page, "08-UI页-写入完成")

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
