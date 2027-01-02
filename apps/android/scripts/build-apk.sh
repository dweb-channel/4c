#!/usr/bin/env bash
# End-to-end Android APK builder:
# 1. Optionally builds Rust crates/cccc-client-core JNI libraries via build-rust-jni.sh
# 2. Optionally runs JVM unit tests (testDebugUnitTest)
# 3. Packages an ABI-filtered Debug or Release APK (signed when CCCC_ANDROID_KEYSTORE_* or signing.properties is set)
# 4. Copies the APK into --out-dir (default: dist/android) with SHA256SUMS and apksigner verification
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ANDROID_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$ANDROID_DIR/../.." && pwd)"

VARIANT="debug"
ABIS=()
SKIP_JNI=0
SKIP_TESTS=0
OUT_DIR="$REPO_ROOT/dist/android"
VERSION_NAME="0.1.0"
VERSION_CODE=""

usage() {
  cat <<EOF
Usage: $(basename "$0") [options]

Options:
  --debug                   Build debug APK (default)
  --release                 Build release APK (minified/shrunk; signed if keystore configured)
  --abi <arm64-v8a|x86_64>  Target ABI (repeatable; default: arm64-v8a and x86_64)
  --skip-jni                Skip rebuilding Rust JNI .so libraries
  --skip-tests              Skip running Gradle JVM unit tests
  --out-dir <dir>           Output directory for staged APK + SHA256SUMS (default: dist/android)
  --version-name <ver>      Override Android versionName (default: 0.1.0)
  --version-code <num>      Override Android versionCode
  -h, --help                Show this help
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --debug)
      VARIANT="debug"
      shift
      ;;
    --release)
      VARIANT="release"
      shift
      ;;
    --abi)
      if [[ $# -lt 2 ]]; then
        echo "Error: --abi requires arm64-v8a or x86_64" >&2
        exit 1
      fi
      ABIS+=("$2")
      shift 2
      ;;
    --skip-jni)
      SKIP_JNI=1
      shift
      ;;
    --skip-tests)
      SKIP_TESTS=1
      shift
      ;;
    --out-dir)
      if [[ $# -lt 2 ]]; then
        echo "Error: --out-dir requires a path" >&2
        exit 1
      fi
      OUT_DIR="$2"
      shift 2
      ;;
    --version-name)
      VERSION_NAME="$2"
      shift 2
      ;;
    --version-code)
      VERSION_CODE="$2"
      shift 2
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      usage >&2
      exit 1
      ;;
  esac
done

if [[ ${#ABIS[@]} -eq 0 ]]; then
  ABIS=("arm64-v8a" "x86_64")
fi

# Auto-discover Java 21 / 17 on macOS Homebrew if JAVA_HOME is unset
if [[ -z "${JAVA_HOME:-}" ]]; then
  for candidate in \
    "/opt/homebrew/opt/openjdk@21/libexec/openjdk.jdk/Contents/Home" \
    "/opt/homebrew/opt/openjdk@17/libexec/openjdk.jdk/Contents/Home" \
    "/usr/local/opt/openjdk@21/libexec/openjdk.jdk/Contents/Home"; do
    if [[ -d "$candidate" ]]; then
      export JAVA_HOME="$candidate"
      break
    fi
  done
fi

if [[ -n "${JAVA_HOME:-}" ]]; then
  export PATH="$JAVA_HOME/bin:$PATH"
fi

# Prefer rustup shims on macOS Homebrew when present so rust-toolchain.toml is respected
if [[ -d "/opt/homebrew/opt/rustup/bin" ]]; then
  export PATH="/opt/homebrew/opt/rustup/bin:$PATH"
fi
if [[ -d "$HOME/.cargo/bin" ]]; then
  export PATH="$HOME/.cargo/bin:$PATH"
fi

if [[ -z "${ANDROID_HOME:-}" ]]; then
  if [[ -n "${ANDROID_SDK_ROOT:-}" ]]; then
    export ANDROID_HOME="$ANDROID_SDK_ROOT"
  elif [[ -d "$HOME/Library/Android/sdk" ]]; then
    export ANDROID_HOME="$HOME/Library/Android/sdk"
  elif [[ -d "$HOME/Android/Sdk" ]]; then
    export ANDROID_HOME="$HOME/Android/Sdk"
  fi
fi

if [[ -z "${ANDROID_HOME:-}" || ! -d "$ANDROID_HOME" ]]; then
  echo "Error: Android SDK not found. Set ANDROID_HOME or install SDK under ~/Library/Android/sdk." >&2
  exit 1
fi

if [[ "$SKIP_JNI" -eq 0 ]]; then
  JNI_ARGS=(--release)
  for abi in "${ABIS[@]}"; do
    JNI_ARGS+=(--abi "$abi")
  done
  "$SCRIPT_DIR/build-rust-jni.sh" "${JNI_ARGS[@]}"
fi

ABI_CSV="$(IFS=,; echo "${ABIS[*]}")"
GRADLE_PROPS=("-PccccAndroidAbis=$ABI_CSV" "-PccccVersionName=$VERSION_NAME")
if [[ -n "$VERSION_CODE" ]]; then
  GRADLE_PROPS+=("-PccccVersionCode=$VERSION_CODE")
fi

GRADLE_TASKS=()
if [[ "$SKIP_TESTS" -eq 0 ]]; then
  GRADLE_TASKS+=("testDebugUnitTest")
fi
if [[ "$VARIANT" == "release" ]]; then
  GRADLE_TASKS+=("assembleRelease")
else
  GRADLE_TASKS+=("assembleDebug")
fi

"$ANDROID_DIR/gradlew" -p "$ANDROID_DIR" "${GRADLE_PROPS[@]}" "${GRADLE_TASKS[@]}" --no-daemon

APK_DIR="$ANDROID_DIR/app/build/outputs/apk/$VARIANT"
if [[ "$VARIANT" == "release" ]]; then
  if [[ -f "$APK_DIR/app-release.apk" ]]; then
    BUILT_APK="$APK_DIR/app-release.apk"
    SIGNED_SUFFIX=""
  elif [[ -f "$APK_DIR/app-release-unsigned.apk" ]]; then
    BUILT_APK="$APK_DIR/app-release-unsigned.apk"
    SIGNED_SUFFIX="-unsigned"
  else
    echo "Error: Release APK not found in $APK_DIR" >&2
    exit 1
  fi
else
  BUILT_APK="$APK_DIR/app-debug.apk"
  SIGNED_SUFFIX=""
fi

if [[ ! -f "$BUILT_APK" ]]; then
  echo "Error: Expected APK not found at $BUILT_APK" >&2
  exit 1
fi

if [[ ${#ABIS[@]} -eq 1 ]]; then
  ABI_LABEL="${ABIS[0]}"
else
  ABI_LABEL="universal"
fi

mkdir -p "$OUT_DIR"
OUT_NAME="4C-companion-${VERSION_NAME}-${ABI_LABEL}-${VARIANT}${SIGNED_SUFFIX}.apk"
OUT_PATH="$OUT_DIR/$OUT_NAME"
cp -f "$BUILT_APK" "$OUT_PATH"

# Verify signature when building debug or signed release APK
if [[ -z "$SIGNED_SUFFIX" ]]; then
  APKSIGNER="$(ls -1 "$ANDROID_HOME"/build-tools/*/apksigner 2>/dev/null | sort -V | tail -n 1 || true)"
  if [[ -n "$APKSIGNER" && -x "$APKSIGNER" ]]; then
    "$APKSIGNER" verify "$OUT_PATH"
  fi
fi

(
  cd "$OUT_DIR"
  if command -v shasum >/dev/null 2>&1; then
    shasum -a 256 ./*.apk > SHA256SUMS
  elif command -v sha256sum >/dev/null 2>&1; then
    sha256sum ./*.apk > SHA256SUMS
  fi
)

echo "Built APK: $OUT_PATH"
ls -lh "$OUT_PATH"
