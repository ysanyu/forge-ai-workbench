#!/usr/bin/env bash
#
# 手工打 DMG，绕开 Tauri 自带的 bundle_dmg.sh。
#
# 为什么需要：本机 PATH 上有 WorkBuddy 沙箱的 grep shim，它在
# `hdiutil info | grep -E --color=never "${dev_name}"` 上会报
# "brackets ([ ]) not balanced"，导致 hdiutil 找不到刚挂载的临时镜像，
# 打包在最后一步失败（app 本身是好的）。CI runner 没有这个 shim，
# 所以只有本地打包会撞上——单独留一条本地路径，别去改 tauri 的生成物。
#
# 用法：
#   bash scripts/make_dmg.sh <Forge.app> <版本> [输出路径]
# 例：
#   bash scripts/make_dmg.sh \
#     src-tauri/target/aarch64-apple-darwin/release/bundle/macos/Forge.app \
#     1.0.4
#
# 与 Tauri 自带打包的差异：没有自定义背景图和图标坐标（那一步要 Finder
# 的 AppleScript 自动化权限），但 Applications 拖放链接在，安装路径不变。
set -euo pipefail

APP=${1:?用法: make_dmg.sh <Forge.app> <版本> [输出路径]}
VER=${2:?缺版本号}
ARCH=$(uname -m)
[ "$ARCH" = "arm64" ] && ARCH=aarch64 || ARCH=x64
OUT=${3:-"$(cd "$(dirname "$APP")/../dmg" && pwd)/Forge_${VER}_${ARCH}.dmg"}

[ -d "$APP" ] || { echo "找不到 app：$APP" >&2; exit 1; }

STAGE=$(mktemp -d)
cleanup() {
  # 中途失败时临时镜像可能还挂着，先 detach 再删目录
  for v in "$STAGE"/mnt/*; do
    [ -d "$v" ] && hdiutil detach "$v" -force >/dev/null 2>&1 || true
  done
  rm -rf "$STAGE"
}
trap cleanup EXIT

SRC="$STAGE/root"
mkdir -p "$SRC"
# ditto 比 cp -R 更能保住 bundle 里的符号链接、权限和扩展属性（代码签名要靠这个）
ditto "$APP" "$SRC/$(basename "$APP")"
ln -s /Applications "$SRC/Applications"

mkdir -p "$(dirname "$OUT")"
rm -f "$OUT"
hdiutil create -volname "Forge" -srcfolder "$SRC" -ov -format UDZO -fs HFS+ "$OUT" >/dev/null

echo "✓ $OUT"
echo "  大小 $(du -h "$OUT" | awk '{print $1}')"
