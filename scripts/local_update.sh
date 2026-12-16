#!/usr/bin/env bash
# 本地构建并安装当前版本到 /Applications/Forge.app。
# 发版后直接跑这个，不用等 GitHub Actions 构建完成。
# 用法：bash scripts/local_update.sh
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

VERSION="$(node -p "require('./package.json').version")"
echo "==> 本地构建 Forge v${VERSION}"
npm run ver:check

KEY="${TAURI_SIGNING_PRIVATE_KEY:-$HOME/.tauri/forge-updater.key}"
if [[ ! -f "$KEY" ]]; then
  echo "缺少 updater 签名私钥：$KEY" >&2
  exit 1
fi

TAURI_SIGNING_PRIVATE_KEY="$KEY" npx tauri build --bundles app

APP_SRC=""
for candidate in \
  "src-tauri/target/release/bundle/macos/Forge.app" \
  "src-tauri/target/aarch64-apple-darwin/release/bundle/macos/Forge.app" \
  "src-tauri/target/x86_64-apple-darwin/release/bundle/macos/Forge.app"; do
  if [[ -d "$candidate" ]]; then
    APP_SRC="$candidate"
    break
  fi
done
if [[ -z "$APP_SRC" ]]; then
  echo "没有找到构建产物 Forge.app" >&2
  exit 1
fi

APP_DEST="/Applications/Forge.app"
if [[ -d "$APP_DEST" ]]; then
  # 运行中替换 bundle 容易读到半旧半新的资源，先停掉旧实例
  pkill -f "$APP_DEST/Contents/MacOS/forge-app" 2>/dev/null || true
  sleep 0.5
  rm -rf "$APP_DEST"
fi
cp -a "$APP_SRC" "$APP_DEST"
xattr -cr "$APP_DEST" 2>/dev/null || true
if command -v codesign >/dev/null 2>&1; then
  # 用稳定的 designated requirement 做本地 ad-hoc 签名：
  # 默认 ad-hoc 签名会绑定 cdhash，改动代码后 macOS 屏幕录制授权会失效，
  # 系统设置里还会出现多个 Forge；这里只按 bundle identifier 约束，
  # 本地版本更新后 TCC 授权可以继续生效，不会再重复弹授权窗口。
  REQ_FILE="$(mktemp)"
  printf 'designated => identifier "com.forge.workbench"\n' > "$REQ_FILE"
  if ! codesign --force --deep --sign - -r "$REQ_FILE" "$APP_DEST" >/dev/null 2>&1; then
    rm -f "$REQ_FILE"
    echo "本地代码签名失败" >&2
    exit 1
  fi
  rm -f "$REQ_FILE"
fi

open -a "$APP_DEST"
echo "✓ 本地已更新到 Forge v${VERSION}（${APP_DEST}）"

# 同步 Gitee 镜像改成默认本机快传：CI 到 Gitee 只有 ~17 KB/s，每次要等几十分钟。
# 令牌优先取 GITEE_TOKEN，其次 ~/.config/forge/gitee-token（首次交互输入后保存本机 0600）。
GITEE_TOKEN_FILE="${FORGE_GITEE_TOKEN_FILE:-$HOME/.config/forge/gitee-token}"
if [[ -n "${GITEE_TOKEN:-}" || -f "$GITEE_TOKEN_FILE" || -t 0 ]]; then
  echo "==> 同步 Forge v${VERSION} 到 Gitee 镜像（本机快传）"
  if ! node scripts/gitee_sync_local.mjs "v${VERSION}"; then
    echo "! Gitee 镜像同步失败（不影响本地更新），可稍后重跑: npm run gitee:sync -- v${VERSION}" >&2
  fi
else
  echo "! 未配置 Gitee 令牌，跳过镜像同步；需要时运行: npm run gitee:sync -- v${VERSION}"
fi
