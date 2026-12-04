#!/bin/bash
# PawLink macOS 免开发者证书一键放行脚本（清除 Gatekeeper 隔离属性并进行本地 Ad-hoc 签名）
set -e

APP_TARGET="/Applications/PawLink.app"
LOCAL_APP="$(cd "$(dirname "$0")" && pwd)/PawLink.app"

if [ -d "$LOCAL_APP" ]; then
  APP_TARGET="$LOCAL_APP"
fi

if [ ! -d "$APP_TARGET" ]; then
  echo "⚠️ 未找到 /Applications/PawLink.app，请先将 DMG 中的 PawLink.app 拖入「应用程序 (Applications)」文件夹后再双击本脚本。"
  read -r -p "按回车键退出..."
  exit 1
fi

echo "🐾 正在为 $APP_TARGET 移除 macOS Gatekeeper 隔离标记 (com.apple.quarantine)..."
xattr -cr "$APP_TARGET"
codesign --force --deep --sign - "$APP_TARGET" >/dev/null 2>&1 || true

echo "✅ 放行完成！现在正在为您启动 PawLink 桌面小狗..."
open "$APP_TARGET"
