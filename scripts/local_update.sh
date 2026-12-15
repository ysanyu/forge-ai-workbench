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
  codesign --force --deep --sign - "$APP_DEST" >/dev/null 2>&1 || true
fi

open -a "$APP_DEST"
echo "✓ 本地已更新到 Forge v${VERSION}（${APP_DEST}）"
