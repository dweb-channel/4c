#!/usr/bin/env bash
# 本地构建 4C iOS 伴侣端正式归档（.xcarchive），供 Xcode Organizer / Transporter 上传 TestFlight。
# 严禁在仓库中提交 Signing.local.xcconfig、证书、Provisioning Profile 或 APNs .p8 私钥。
#
# 用法：
#   ./apps/ios/scripts/archive-testflight.sh
# 可选环境变量：
#   SKIP_RUST_XCFRAMEWORK=1      跳过重编 Rust 双架构 XCFramework（前提是本地已为最新）
#   ARCHIVE_PATH=/path/to/4C.xcarchive

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
IOS_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
SIGNING_LOCAL="${IOS_DIR}/Config/Signing.local.xcconfig"
ARCHIVE_PATH="${ARCHIVE_PATH:-${IOS_DIR}/build/CCCCCompanion.xcarchive}"

if [[ ! -f "${SIGNING_LOCAL}" ]]; then
  echo "错误：未找到本地签名配置 ${SIGNING_LOCAL}" >&2
  echo "请先复制模板并填入您的 Apple Developer 信息（该文件已被 .gitignore 排除，绝不进仓库）：" >&2
  echo "  cp apps/ios/Config/Signing.xcconfig apps/ios/Config/Signing.local.xcconfig" >&2
  echo "并设置 DEVELOPMENT_TEAM、CCCC_BUNDLE_ID_PREFIX、CCCC_APP_GROUP_ID、CCCC_KEYCHAIN_GROUP_SUFFIX、CCCC_APS_ENVIRONMENT = production" >&2
  exit 1
fi

if ! grep -Eq '^[[:space:]]*DEVELOPMENT_TEAM[[:space:]]*=[[:space:]]*[A-Z0-9]{10}[[:space:]]*$' "${SIGNING_LOCAL}"; then
  echo "错误：${SIGNING_LOCAL} 中未检测到有效的 10 位 DEVELOPMENT_TEAM。" >&2
  exit 1
fi

if [[ "${SKIP_RUST_XCFRAMEWORK:-0}" != "1" ]]; then
  echo ">>> 1/3 构建最新 release 双架构 Rust XCFramework（真机 + 模拟器）..."
  "${SCRIPT_DIR}/build-rust-xcframework.sh" --release
fi

echo ">>> 2/3 运行核心单测（swift test）..."
(cd "${IOS_DIR}" && swift test)

echo ">>> 3/3 生成 iOS TestFlight 归档（${ARCHIVE_PATH}）..."
mkdir -p "$(dirname "${ARCHIVE_PATH}")"
rm -rf "${ARCHIVE_PATH}"

xcodebuild \
  -project "${IOS_DIR}/CCCCCompanion.xcodeproj" \
  -scheme CCCCCompanion \
  -configuration Release \
  -destination 'generic/platform=iOS' \
  -archivePath "${ARCHIVE_PATH}" \
  -allowProvisioningUpdates \
  archive

echo ">>> 归档完成：${ARCHIVE_PATH}"
echo "下一步：在 Xcode 中打开该 .xcarchive（open \"${ARCHIVE_PATH}\"），点击 Distribute App -> TestFlight & App Store 上传。"
