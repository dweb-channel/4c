#!/usr/bin/env bash
set -euo pipefail

# Build crates/cccc-client-core as an Apple XCFramework (iOS device + simulator)
# and stage the generated Swift UniFFI bindings for apps/ios/Package.swift.
#
# Usage:
#   ./apps/ios/scripts/build-rust-xcframework.sh [--debug|--release] [--sim-only] [--refresh-bindings]

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
IOS_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
REPO_ROOT="$(cd "${IOS_DIR}/../.." && pwd)"

PROFILE="release"
SIM_ONLY=0
REFRESH_BINDINGS=0
INCLUDE_X86_SIM=0

for arg in "$@"; do
  case "${arg}" in
    --debug)
      PROFILE="debug"
      ;;
    --release)
      PROFILE="release"
      ;;
    --sim-only)
      SIM_ONLY=1
      ;;
    --refresh-bindings)
      REFRESH_BINDINGS=1
      ;;
    --include-x86-sim)
      INCLUDE_X86_SIM=1
      ;;
    -h|--help)
      sed -n '3,9p' "$0"
      exit 0
      ;;
    *)
      echo "Unknown option: ${arg}" >&2
      exit 1
      ;;
  esac
done

require_cmd() {
  if ! command -v "$1" >/dev/null 2>&1; then
    echo "Missing required tool: $1" >&2
    exit 1
  fi
}

require_cmd cargo
require_cmd rustup
require_cmd xcodebuild
require_cmd lipo

TARGET_IOS_DEVICE="aarch64-apple-ios"
TARGET_IOS_SIM_ARM64="aarch64-apple-ios-sim"
TARGET_IOS_SIM_X86="x86_64-apple-ios"

REQUIRED_TARGETS=("${TARGET_IOS_SIM_ARM64}")
if [[ "${SIM_ONLY}" -eq 0 ]]; then
  REQUIRED_TARGETS+=("${TARGET_IOS_DEVICE}")
fi
if [[ "${INCLUDE_X86_SIM}" -eq 1 ]]; then
  REQUIRED_TARGETS+=("${TARGET_IOS_SIM_X86}")
fi

INSTALLED_TARGETS="$(rustup target list --installed)"
MISSING_TARGETS=()
for triple in "${REQUIRED_TARGETS[@]}"; do
  if ! grep -qx "${triple}" <<<"${INSTALLED_TARGETS}"; then
    MISSING_TARGETS+=("${triple}")
  fi
done

if [[ "${#MISSING_TARGETS[@]}" -gt 0 ]]; then
  echo "Missing Rust iOS target(s): ${MISSING_TARGETS[*]}" >&2
  echo "Install them with:" >&2
  echo "  rustup target add ${MISSING_TARGETS[*]}" >&2
  exit 1
fi

CARGO_PROFILE_ARGS=()
if [[ "${PROFILE}" == "release" ]]; then
  CARGO_PROFILE_ARGS+=(--release)
fi

BINDINGS_SRC_DIR="${REPO_ROOT}/crates/cccc-client-core/bindings/swift"
if [[ "${REFRESH_BINDINGS}" -eq 1 ]]; then
  echo "==> Regenerating UniFFI Swift bindings"
  (
    cd "${REPO_ROOT}"
    cargo run -p cccc-client-core --features bindgen --bin cccc-client-core-bindgen
  )
fi

for required_file in CcccClientCore.swift CcccClientCoreFFI.h CcccClientCoreFFI.modulemap; do
  if [[ ! -f "${BINDINGS_SRC_DIR}/${required_file}" ]]; then
    echo "Missing UniFFI binding artifact: ${BINDINGS_SRC_DIR}/${required_file}" >&2
    exit 1
  fi
done

build_staticlib() {
  local triple="$1"
  echo "==> Building cccc-client-core (${PROFILE}, ${triple})"
  (
    cd "${REPO_ROOT}"
    IPHONEOS_DEPLOYMENT_TARGET=17.0 \
    cargo rustc \
      -p cccc-client-core \
      --features mobile \
      --lib \
      --crate-type staticlib \
      "${CARGO_PROFILE_ARGS[@]}" \
      --target "${triple}"
  )
}

for triple in "${REQUIRED_TARGETS[@]}"; do
  build_staticlib "${triple}"
done

STAGING_DIR="$(mktemp -d "${TMPDIR:-/tmp}/cccc-ios-xcframework.XXXXXX")"
trap 'rm -rf "${STAGING_DIR}"' EXIT

HEADERS_DIR="${STAGING_DIR}/headers"
mkdir -p "${HEADERS_DIR}"
cp "${BINDINGS_SRC_DIR}/CcccClientCoreFFI.h" "${HEADERS_DIR}/CcccClientCoreFFI.h"
cp "${BINDINGS_SRC_DIR}/CcccClientCoreFFI.modulemap" "${HEADERS_DIR}/module.modulemap"

SIM_ARM64_LIB="${REPO_ROOT}/target/${TARGET_IOS_SIM_ARM64}/${PROFILE}/libcccc_client_core.a"
SIM_LIB_PATH="${SIM_ARM64_LIB}"
if [[ "${INCLUDE_X86_SIM}" -eq 1 ]]; then
  SIM_X86_LIB="${REPO_ROOT}/target/${TARGET_IOS_SIM_X86}/${PROFILE}/libcccc_client_core.a"
  SIM_LIB_PATH="${STAGING_DIR}/libcccc_client_core_sim.a"
  lipo -create "${SIM_ARM64_LIB}" "${SIM_X86_LIB}" -output "${SIM_LIB_PATH}"
fi

XCFRAMEWORK_OUT="${IOS_DIR}/Frameworks/CcccClientCoreFFI.xcframework"
rm -rf "${XCFRAMEWORK_OUT}"
mkdir -p "${IOS_DIR}/Frameworks"

XCFRAMEWORK_ARGS=(
  -create-xcframework
  -library "${SIM_LIB_PATH}"
  -headers "${HEADERS_DIR}"
)

if [[ "${SIM_ONLY}" -eq 0 ]]; then
  DEVICE_LIB="${REPO_ROOT}/target/${TARGET_IOS_DEVICE}/${PROFILE}/libcccc_client_core.a"
  XCFRAMEWORK_ARGS+=(
    -library "${DEVICE_LIB}"
    -headers "${HEADERS_DIR}"
  )
fi

XCFRAMEWORK_ARGS+=(-output "${XCFRAMEWORK_OUT}")

echo "==> Packaging ${XCFRAMEWORK_OUT}"
xcodebuild "${XCFRAMEWORK_ARGS[@]}"

BINDINGS_STAGE_DIR="${IOS_DIR}/Sources/CcccClientCoreBindings"
mkdir -p "${BINDINGS_STAGE_DIR}"
cp "${BINDINGS_SRC_DIR}/CcccClientCore.swift" "${BINDINGS_STAGE_DIR}/CcccClientCore.swift"

# Invalidate SwiftPM cached manifest so Package.swift re-detects the new XCFramework immediately.
touch "${IOS_DIR}/Package.swift"

echo "==> Done"
echo "    XCFramework: ${XCFRAMEWORK_OUT}"
echo "    Bindings:    ${BINDINGS_STAGE_DIR}/CcccClientCore.swift"
echo "    Package.swift will automatically link CcccClientCoreFFI on the next build."
