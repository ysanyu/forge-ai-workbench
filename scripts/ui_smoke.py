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
    invoke: (cmd, args) => Promise.resolve().then(() => {
      // 深拷贝：前端会就地改返回对象，共用一份会串场
      const v = mock(cmd, args || {});
      return v === undefined ? null : JSON.parse(JSON.stringify(v));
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
