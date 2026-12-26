#!/usr/bin/env bash
# 构建 4C macOS Tauri 2 应用包与 DMG（不含任何真实证书或私钥）。
#
# 可选环境变量：
#   SKIP_WEB_BUILD=1                 跳过前端 web/dist 构建检查（前提是 ../../web/dist 已存在）
#   SIDECAR_BIN=/path/to/cccc        将指定 cccc 二进制作为 externalBin 打包进 .app
#   APPLE_SIGNING_IDENTITY="..."     Developer ID Application 签名身份（不设则做本地未签名构建）
#   APPLE_ID / APPLE_PASSWORD / APPLE_TEAM_ID 或 APPLE_API_KEY / APPLE_API_ISSUER / APPLE_API_KEY_PATH
#                                    Tauri 原生支持的 macOS 公证环境变量
#   TAURI_SIGNING_PRIVATE_KEY        minisign 更新包私钥（不设则不生成 .sig）

set -euo pipefail

# 清除可能从父 cargo 进程继承的 toolchain 覆盖，确保命中 apps/mac-tauri/rust-toolchain.toml (1.94.0)
unset RUSTUP_TOOLCHAIN CARGO RUSTUP_TOOLCHAIN_SOURCE CARGO_PKG_RUST_VERSION

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
APP_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
REPO_ROOT="$(cd "${APP_DIR}/../.." && pwd)"
WEB_DIR="${REPO_ROOT}/web"
TAURI_DIR="${APP_DIR}/src-tauri"

if [[ "${SKIP_WEB_BUILD:-0}" != "1" ]]; then
  if [[ ! -d "${WEB_DIR}/dist" ]]; then
    echo ">>> 未检测到 web/dist，开始构建前端静态产物..."
    (cd "${WEB_DIR}" && npm run build)
  else
    echo ">>> 复用已有前端产物：${WEB_DIR}/dist"
  fi
fi

if [[ ! -d "${WEB_DIR}/dist" ]]; then
  echo "错误：缺少前端产物目录 ${WEB_DIR}/dist，无法打包生产应用。" >&2
  exit 1
fi

EXTRA_CONFIG_ARGS=()

if [[ -n "${SIDECAR_BIN:-}" ]]; then
  "${SCRIPT_DIR}/stage-sidecar.sh" "${SIDECAR_BIN}"
  EXTRA_CONFIG_ARGS+=(--config '{"bundle":{"externalBin":["binaries/cccc"]}}')
fi

# 支持通过 TAURI_UPDATER_PUBKEY 在打包期注入正式 minisign 公钥，避免仓库残留占位符
if [[ -n "${TAURI_UPDATER_PUBKEY:-}" ]]; then
  PUBKEY_ESCAPED="${TAURI_UPDATER_PUBKEY//\"/\\\"}"
  EXTRA_CONFIG_ARGS+=(--config "{\"plugins\":{\"updater\":{\"pubkey\":\"${PUBKEY_ESCAPED}\"}}}")
fi

# 本地未提供 minisign 私钥时自动关闭 updater 签名产物生成，确保本地构建零报错
if [[ -z "${TAURI_SIGNING_PRIVATE_KEY:-}" ]]; then
  echo ">>> 未设置 TAURI_SIGNING_PRIVATE_KEY，跳过 updater 签名产物（本地构建模式）。"
  EXTRA_CONFIG_ARGS+=(--config '{"bundle":{"createUpdaterArtifacts":false}}')
fi

if [[ -n "${APPLE_SIGNING_IDENTITY:-}" ]]; then
  echo ">>> 已检测到 APPLE_SIGNING_IDENTITY，启用 macOS 代码签名与 Hardened Runtime。"
fi

echo ">>> 开始执行 cargo tauri build (app + dmg)..."
cd "${TAURI_DIR}"
cargo tauri build --bundles app,dmg "${EXTRA_CONFIG_ARGS[@]}"

echo ">>> 构建完成，产物位于：${TAURI_DIR}/target/release/bundle/"
