#!/usr/bin/env bash
# 使用本机 Apple Developer 环境变量对已签名 DMG 执行 notarytool 公证并装订票据（stapler）。
# 严禁在仓库中硬编码任何证书、Team ID、密码或 API 私钥。
#
# 支持两种官方鉴权方式（二选一）：
#   方式 A（推荐，App Store Connect API Key）：
#     NOTARY_KEY_PATH=/path/to/AuthKey_XXXX.p8
#     NOTARY_KEY_ID=XXXXXXXXXX
#     NOTARY_ISSUER_ID=xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx
#   方式 B（Keychain Profile，预先通过 `xcrun notarytool store-credentials` 创建）：
#     NOTARY_KEYCHAIN_PROFILE=cccc-notary
#
# 用法：
#   ./scripts/notarize-dmg.sh /path/to/4C_0.4.87_aarch64.dmg

set -euo pipefail

DMG_PATH="${1:-}"
if [[ -z "${DMG_PATH}" || ! -f "${DMG_PATH}" ]]; then
  echo "用法：$0 <path-to-dmg>" >&2
  exit 1
fi

AUTH_ARGS=()
if [[ -n "${NOTARY_KEYCHAIN_PROFILE:-}" ]]; then
  AUTH_ARGS=(--keychain-profile "${NOTARY_KEYCHAIN_PROFILE}")
elif [[ -n "${NOTARY_KEY_PATH:-}" && -n "${NOTARY_KEY_ID:-}" && -n "${NOTARY_ISSUER_ID:-}" ]]; then
  AUTH_ARGS=(
    --key "${NOTARY_KEY_PATH}"
    --key-id "${NOTARY_KEY_ID}"
    --issuer "${NOTARY_ISSUER_ID}"
  )
else
  echo "错误：未提供公证鉴权环境变量。" >&2
  echo "请设置 NOTARY_KEYCHAIN_PROFILE，或设置 NOTARY_KEY_PATH + NOTARY_KEY_ID + NOTARY_ISSUER_ID。" >&2
  exit 1
fi

echo ">>> 提交公证：${DMG_PATH}"
xcrun notarytool submit "${DMG_PATH}" "${AUTH_ARGS[@]}" --wait

echo ">>> 装订公证票据（stapler）..."
xcrun stapler staple "${DMG_PATH}"
xcrun stapler validate "${DMG_PATH}"

echo ">>> 公证并校验完成：${DMG_PATH}"
