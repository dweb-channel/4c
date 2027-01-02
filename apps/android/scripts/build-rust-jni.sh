#!/usr/bin/env bash
# 一键使用 cargo-ndk 构建 crates/cccc-client-core 的 Android JNI 动态库（arm64-v8a / x86_64），
# 输出至 apps/android/app/src/main/jniLibs/ 供 UniFFI Kotlin 绑定加载。
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ANDROID_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$ANDROID_DIR/../.." && pwd)"
CRATE_DIR="$REPO_ROOT/crates/cccc-client-core"
JNILIBS_DIR="$ANDROID_DIR/app/src/main/jniLibs"
MIN_SDK_LEVEL="${ANDROID_MIN_SDK:-26}"
PROFILE="release"
TARGETS=("arm64-v8a" "x86_64")

usage() {
  cat <<EOF
用法: $(basename "$0") [--debug|--release] [--abi <arm64-v8a|x86_64>]

选项:
  --debug            构建 debug 版本 .so（默认 release）
  --release          构建 release 版本 .so
  --abi <abi>        仅构建指定 ABI（可重复传入，默认 arm64-v8a 与 x86_64）
  -h, --help         显示帮助
EOF
}

CUSTOM_ABIS=()
while [[ $# -gt 0 ]]; do
  case "$1" in
    --debug)
      PROFILE="debug"
      shift
      ;;
    --release)
      PROFILE="release"
      shift
      ;;
    --abi)
      if [[ $# -lt 2 ]]; then
        echo "错误: --abi 需要提供目标架构（arm64-v8a 或 x86_64）" >&2
        exit 1
      fi
      CUSTOM_ABIS+=("$2")
      shift 2
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "未知参数: $1" >&2
      usage >&2
      exit 1
      ;;
  esac
done

if [[ ${#CUSTOM_ABIS[@]} -gt 0 ]]; then
  TARGETS=("${CUSTOM_ABIS[@]}")
fi

if ! command -v cargo >/dev/null 2>&1; then
  echo "错误: 未找到 cargo，请先安装 Rust 工具链。" >&2
  exit 1
fi

if ! command -v cargo-ndk >/dev/null 2>&1; then
  echo "错误: 未找到 cargo-ndk，请先执行: cargo install cargo-ndk" >&2
  exit 1
fi

# 自动发现 Android NDK
if [[ -z "${ANDROID_NDK_HOME:-}" ]]; then
  SDK_ROOT="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Library/Android/sdk}}"
  if [[ -d "$SDK_ROOT/ndk" ]]; then
    LATEST_NDK="$(ls -1 "$SDK_ROOT/ndk" | sort -V | tail -n 1 || true)"
    if [[ -n "$LATEST_NDK" ]]; then
      export ANDROID_NDK_HOME="$SDK_ROOT/ndk/$LATEST_NDK"
    fi
  fi
fi

if [[ -z "${ANDROID_NDK_HOME:-}" || ! -d "$ANDROID_NDK_HOME" ]]; then
  echo "错误: 未找到 Android NDK，请设置 ANDROID_NDK_HOME 或在 Android SDK 中安装 NDK。" >&2
  exit 1
fi

if [[ ! -f "$CRATE_DIR/Cargo.toml" ]]; then
  echo "错误: 未找到 $CRATE_DIR/Cargo.toml" >&2
  exit 1
fi

# 校验所需 Rust target 是否已安装（兼容 macOS 默认 Bash 3.2，不用 declare -A）
abi_to_triple() {
  case "$1" in
    arm64-v8a) echo "aarch64-linux-android" ;;
    x86_64) echo "x86_64-linux-android" ;;
    *) echo "" ;;
  esac
}

MISSING_TARGETS=()
for abi in "${TARGETS[@]}"; do
  triple="$(abi_to_triple "$abi")"
  if [[ -z "$triple" ]]; then
    echo "错误: 不支持的 ABI '$abi'（仅支持 arm64-v8a / x86_64）" >&2
    exit 1
  fi
  if command -v rustup >/dev/null 2>&1; then
    if ! rustup target list --installed | grep -qx "$triple"; then
      MISSING_TARGETS+=("$triple")
    fi
  fi
done

if [[ ${#MISSING_TARGETS[@]} -gt 0 ]]; then
  echo "缺少 Rust Android 目标，请先执行:" >&2
  echo "  rustup target add ${MISSING_TARGETS[*]}" >&2
  exit 1
fi

mkdir -p "$JNILIBS_DIR"

NDK_ARGS=(--platform "$MIN_SDK_LEVEL" -o "$JNILIBS_DIR")
for abi in "${TARGETS[@]}"; do
  NDK_ARGS+=(-t "$abi")
done

CARGO_PROFILE_ARGS=()
if [[ "$PROFILE" == "release" ]]; then
  CARGO_PROFILE_ARGS+=(--release)
fi

echo "正在使用 NDK ($ANDROID_NDK_HOME) 构建 libcccc_client_core.so [${TARGETS[*]}] ($PROFILE)..."

# 若 Cargo.toml 尚未将 crate-type 包含 cdylib，则通过 cargo rustc 指定 cdylib；否则直接 cargo ndk build
if grep -Eq 'crate-type\s*=.*cdylib' "$CRATE_DIR/Cargo.toml"; then
  (
    cd "$REPO_ROOT"
    cargo ndk "${NDK_ARGS[@]}" build \
      -p cccc-client-core \
      --features mobile \
      "${CARGO_PROFILE_ARGS[@]}"
  )
else
  for abi in "${TARGETS[@]}"; do
    triple="$(abi_to_triple "$abi")"
    out_dir="$JNILIBS_DIR/$abi"
    mkdir -p "$out_dir"
    (
      cd "$REPO_ROOT"
      cargo ndk --platform "$MIN_SDK_LEVEL" -t "$abi" rustc \
        -p cccc-client-core \
        --lib \
        --features mobile \
        --crate-type cdylib \
        "${CARGO_PROFILE_ARGS[@]}"
    )
    so_src="$REPO_ROOT/target/$triple/$PROFILE/libcccc_client_core.so"
    if [[ ! -f "$so_src" ]]; then
      echo "错误: 构建完成但未找到产物 $so_src" >&2
      exit 1
    fi
    cp "$so_src" "$out_dir/libcccc_client_core.so"
  done
fi

echo "JNI 动态库已输出到 $JNILIBS_DIR:"
ls -lh "$JNILIBS_DIR"/*/libcccc_client_core.so
