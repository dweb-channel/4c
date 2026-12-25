#!/usr/bin/env bash
# 将已编译的 cccc 二进制暂存到 src-tauri/binaries/，按 Tauri externalBin 目标三元组命名。
# 用法：
#   ./scripts/stage-sidecar.sh [/path/to/cccc] [target-triple]

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
APP_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
REPO_ROOT="$(cd "${APP_DIR}/../.." && pwd)"

SOURCE_BIN="${1:-${REPO_ROOT}/target/release/cccc}"
TARGET_TRIPLE="${2:-$(rustc -vV | awk '/^host:/ { print $2 }')}"

if [[ ! -x "${SOURCE_BIN}" ]]; then
  echo "错误：未找到可执行的 cccc 二进制：${SOURCE_BIN}" >&2
  echo "请先在仓库根目录构建（cargo build --release -p cccc-cli），或显式传入二进制路径。" >&2
  exit 1
fi

BIN_DIR="${APP_DIR}/src-tauri/binaries"
DEST_BIN="${BIN_DIR}/cccc-${TARGET_TRIPLE}"

mkdir -p "${BIN_DIR}"
cp "${SOURCE_BIN}" "${DEST_BIN}"
chmod +x "${DEST_BIN}"

echo "已暂存 sidecar：${DEST_BIN}"
