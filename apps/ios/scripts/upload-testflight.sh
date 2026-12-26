#!/usr/bin/env bash
# 非交互式上传 4C iOS 归档（.xcarchive）至 TestFlight。
#
# 安全约束：
# - 仅在进程内静默读取本机隔离凭据文件 ~/.appstoreconnect/cccc-upload.env 与 .p8 私钥；
# - 严禁打印、回显或落盘任何 Key ID、Issuer ID、Team ID、邮箱或私钥明文；
# - 自动使用干净系统 PATH（/usr/bin:/bin:/usr/sbin:/sbin）避开 Homebrew rsync 冲突。
#
# 用法：
#   ./apps/ios/scripts/upload-testflight.sh [ARCHIVE_PATH]
#   ./apps/ios/scripts/upload-testflight.sh --check [ARCHIVE_PATH]
#
# 可选环境变量：
#   ARCHIVE_PATH   指定 .xcarchive 路径（未传参时自动选取 apps/ios/build/ 下最新归档）
#   ASC_ENV_FILE   指定凭据配置文件路径（默认 ~/.appstoreconnect/cccc-upload.env）

set -euo pipefail

# 强制干净系统 PATH，避免 Homebrew rsync 与 xcodebuild 分发参数（--extended-attributes）冲突
export PATH="/usr/bin:/bin:/usr/sbin:/sbin"

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
IOS_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
SIGNING_LOCAL="${IOS_DIR}/Config/Signing.local.xcconfig"
ASC_ENV_FILE="${ASC_ENV_FILE:-${HOME}/.appstoreconnect/cccc-upload.env}"

CHECK_ONLY=0
POSITIONAL_ARCHIVE=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --check)
      CHECK_ONLY=1
      shift
      ;;
    -h|--help)
      sed -n '2,16p' "$0" | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    -*)
      echo "错误：未知参数 $1（可用：--check、--help）" >&2
      exit 1
      ;;
    *)
      if [[ -n "${POSITIONAL_ARCHIVE}" ]]; then
        echo "错误：最多指定一个 .xcarchive 路径" >&2
        exit 1
      fi
      POSITIONAL_ARCHIVE="$1"
      shift
      ;;
  esac
done

print_setup_guide() {
  cat >&2 <<'EOF'

尚未完成本机 App Store Connect API Key 配置，请按以下 3 步在本机配置一次（后续即可全自动上传，无需再点 Xcode）：
  1. 打开 App Store Connect -> Users and Access -> Integrations -> App Store Connect API，
     生成一个新的 API Key（权限选 App Manager 即可），下载 .p8 文件并记下 Key ID 与 Issuer ID。
  2. 将 .p8 放到本机隔离目录并锁定权限：
       mkdir -p ~/.appstoreconnect/private_keys
       chmod 700 ~/.appstoreconnect ~/.appstoreconnect/private_keys
       mv ~/Downloads/AuthKey_<KeyID>.p8 ~/.appstoreconnect/private_keys/
       chmod 600 ~/.appstoreconnect/private_keys/AuthKey_<KeyID>.p8
  3. 创建本机配置文件 ~/.appstoreconnect/cccc-upload.env（不要发到聊天或提交到仓库）：
       cat <<'ENV' > ~/.appstoreconnect/cccc-upload.env
       ASC_KEY_ID=<你的 Key ID>
       ASC_ISSUER_ID=<你的 Issuer ID>
       ENV
       chmod 600 ~/.appstoreconnect/cccc-upload.env
EOF
}

get_file_mode() {
  local target="$1"
  if stat -f '%Lp' "${target}" >/dev/null 2>&1; then
    stat -f '%Lp' "${target}"
  else
    stat -c '%a' "${target}"
  fi
}

assert_private_file_permissions() {
  local target="$1"
  local label="$2"
  local mode
  mode="$(get_file_mode "${target}")"
  # 仅允许所有者读写（末两位权限位必须为 00，即 group/other 无任何权限）
  if [[ ! "${mode}" =~ ^[0-7]?[0-7]00$ ]]; then
    echo "错误：${label} 权限过于宽松（当前 ${mode}），请先执行 chmod 600 锁定后再试。" >&2
    exit 2
  fi
}

trim_value() {
  local v="$1"
  # 去掉行尾 CR 与首尾空白
  v="${v%$'\r'}"
  v="${v#"${v%%[![:space:]]*}"}"
  v="${v%"${v##*[![:space:]]}"}"
  # 去掉成对单引号或双引号
  if [[ "${#v}" -ge 2 ]]; then
    if [[ "${v:0:1}" == '"' && "${v: -1}" == '"' ]] || [[ "${v:0:1}" == "'" && "${v: -1}" == "'" ]]; then
      v="${v:1:${#v}-2}"
    fi
  fi
  printf '%s' "${v}"
}

expand_tilde() {
  local p="$1"
  case "${p}" in
    "~")
      printf '%s' "${HOME}"
      ;;
    "~/"*)
      printf '%s/%s' "${HOME}" "${p#~/}"
      ;;
    *)
      printf '%s' "${p}"
      ;;
  esac
}

resolve_archive_path() {
  if [[ -n "${POSITIONAL_ARCHIVE}" ]]; then
    printf '%s' "${POSITIONAL_ARCHIVE}"
    return
  fi
  if [[ -n "${ARCHIVE_PATH:-}" ]]; then
    printf '%s' "${ARCHIVE_PATH}"
    return
  fi
  # 自动选取 apps/ios/build/ 下最近修改的 .xcarchive
  local latest=""
  if [[ -d "${IOS_DIR}/build" ]]; then
    latest="$(ls -1dt "${IOS_DIR}"/build/*.xcarchive 2>/dev/null | head -n 1 || true)"
  fi
  if [[ -n "${latest}" ]]; then
    printf '%s' "${latest}"
  else
    printf '%s' "${IOS_DIR}/build/CCCCCompanion.xcarchive"
  fi
}

# 1. 校验本机凭据文件（逐行白名单解析，禁止 source 执行任意脚本）
if [[ ! -f "${ASC_ENV_FILE}" ]]; then
  echo "错误：未找到本机上传凭据配置文件 ~/.appstoreconnect/cccc-upload.env" >&2
  print_setup_guide
  exit 2
fi
assert_private_file_permissions "${ASC_ENV_FILE}" "凭据配置文件"

ASC_KEY_ID=""
ASC_ISSUER_ID=""
ASC_KEY_PATH=""

while IFS= read -r raw_line || [[ -n "${raw_line}" ]]; do
  line="${raw_line%$'\r'}"
  line="${line#"${line%%[![:space:]]*}"}"
  [[ -z "${line}" || "${line:0:1}" == "#" ]] && continue
  # 允许可选 export 前缀
  if [[ "${line}" == export[[:space:]]* ]]; then
    line="${line#export}"
    line="${line#"${line%%[![:space:]]*}"}"
  fi
  [[ "${line}" != *=* ]] && continue
  key="${line%%=*}"
  key="${key%"${key##*[![:space:]]}"}"
  val="$(trim_value "${line#*=}")"
  case "${key}" in
    ASC_KEY_ID) ASC_KEY_ID="${val}" ;;
    ASC_ISSUER_ID) ASC_ISSUER_ID="${val}" ;;
    ASC_KEY_PATH) ASC_KEY_PATH="${val}" ;;
    *) ;;
  esac
done < "${ASC_ENV_FILE}"

if [[ -z "${ASC_KEY_ID}" || -z "${ASC_ISSUER_ID}" ]]; then
  echo "错误：凭据配置文件缺少 ASC_KEY_ID 或 ASC_ISSUER_ID。" >&2
  print_setup_guide
  exit 2
fi

if [[ ! "${ASC_KEY_ID}" =~ ^[A-Za-z0-9]{6,20}$ ]]; then
  echo "错误：ASC_KEY_ID 格式异常（应为 App Store Connect 生成的字母数字 Key ID）。" >&2
  exit 2
fi

if [[ ! "${ASC_ISSUER_ID}" =~ ^[0-9A-Fa-f-]{32,40}$ ]]; then
  echo "错误：ASC_ISSUER_ID 格式异常（应为 App Store Connect 的 UUID Issuer ID）。" >&2
  exit 2
fi

if [[ -n "${ASC_KEY_PATH}" ]]; then
  ASC_KEY_PATH="$(expand_tilde "${ASC_KEY_PATH}")"
else
  ASC_KEY_PATH="${HOME}/.appstoreconnect/private_keys/AuthKey_${ASC_KEY_ID}.p8"
fi

if [[ ! -f "${ASC_KEY_PATH}" ]]; then
  echo "错误：未找到对应的 .p8 私钥文件（默认位置：~/.appstoreconnect/private_keys/AuthKey_<KeyID>.p8）。" >&2
  print_setup_guide
  exit 2
fi
# xcodebuild -authenticationKeyPath 要求绝对路径
ASC_KEY_PATH="$(cd "$(dirname "${ASC_KEY_PATH}")" && pwd)/$(basename "${ASC_KEY_PATH}")"
assert_private_file_permissions "${ASC_KEY_PATH}" ".p8 私钥文件"

if ! head -n 1 "${ASC_KEY_PATH}" | tr -d '\r' | grep -qx -- '-----BEGIN PRIVATE KEY-----'; then
  echo "错误：.p8 私钥文件头格式不正确（未检测到 PKCS#8 PRIVATE KEY）。" >&2
  exit 2
fi

# 2. 校验本地签名配置与 Team ID
if [[ ! -f "${SIGNING_LOCAL}" ]]; then
  echo "错误：未找到本地签名配置 apps/ios/Config/Signing.local.xcconfig" >&2
  exit 1
fi

TEAM_ID="$(
  sed -nE 's/^[[:space:]]*DEVELOPMENT_TEAM[[:space:]]*=[[:space:]]*([A-Z0-9]{10})[[:space:]]*$/\1/p' "${SIGNING_LOCAL}" \
    | head -n 1
)"
if [[ -z "${TEAM_ID}" ]]; then
  echo "错误：apps/ios/Config/Signing.local.xcconfig 中未检测到有效的 10 位 DEVELOPMENT_TEAM。" >&2
  exit 1
fi

# 3. 校验目标 .xcarchive
TARGET_ARCHIVE="$(resolve_archive_path)"
if [[ ! -d "${TARGET_ARCHIVE}" || ! -f "${TARGET_ARCHIVE}/Info.plist" ]]; then
  echo "错误：未找到有效的归档目录（${TARGET_ARCHIVE}），请先运行 ./apps/ios/scripts/archive-testflight.sh。" >&2
  exit 1
fi

APP_SHORT_VER="$(/usr/libexec/PlistBuddy -c 'Print :ApplicationProperties:CFBundleShortVersionString' "${TARGET_ARCHIVE}/Info.plist" 2>/dev/null || echo 'unknown')"
APP_BUILD_VER="$(/usr/libexec/PlistBuddy -c 'Print :ApplicationProperties:CFBundleVersion' "${TARGET_ARCHIVE}/Info.plist" 2>/dev/null || echo 'unknown')"

if [[ "${CHECK_ONLY}" -eq 1 ]]; then
  echo ">>> 校验通过：凭据文件权限安全、签名配置有效、目标归档就绪（$(basename "${TARGET_ARCHIVE}") · ${APP_SHORT_VER} (${APP_BUILD_VER})）。"
  exit 0
fi

# 4. 创建临时目录与 ExportOptions.plist（退出自动彻底清理）
WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/cccc-tf-upload.XXXXXX")"
chmod 700 "${WORK_DIR}"
cleanup() {
  rm -rf "${WORK_DIR}"
}
trap cleanup EXIT INT TERM

EXPORT_PLIST="${WORK_DIR}/ExportOptions.plist"
EXPORT_OUT="${WORK_DIR}/export"
LOG_FILE="${WORK_DIR}/xcodebuild-upload.log"
mkdir -p "${EXPORT_OUT}"

cat > "${EXPORT_PLIST}" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>destination</key>
  <string>upload</string>
  <key>method</key>
  <string>app-store-connect</string>
  <key>signingStyle</key>
  <string>automatic</string>
  <key>stripSwiftSymbols</key>
  <true/>
  <key>teamID</key>
  <string>${TEAM_ID}</string>
  <key>uploadSymbols</key>
  <true/>
</dict>
</plist>
EOF
chmod 600 "${EXPORT_PLIST}"

# 5. 执行非交互式 TestFlight 上传（静默传入凭据，日志脱敏后再反馈）
echo ">>> 开始非交互式上传 TestFlight：$(basename "${TARGET_ARCHIVE}")（${APP_SHORT_VER} (${APP_BUILD_VER})）..."

set +e
xcodebuild \
  -exportArchive \
  -archivePath "${TARGET_ARCHIVE}" \
  -exportPath "${EXPORT_OUT}" \
  -exportOptionsPlist "${EXPORT_PLIST}" \
  -allowProvisioningUpdates \
  -authenticationKeyPath "${ASC_KEY_PATH}" \
  -authenticationKeyID "${ASC_KEY_ID}" \
  -authenticationKeyIssuerID "${ASC_ISSUER_ID}" \
  >"${LOG_FILE}" 2>&1
UPLOAD_EXIT=$?
set -e

if [[ "${UPLOAD_EXIT}" -eq 0 ]]; then
  echo ">>> 上传成功：${APP_SHORT_VER} (${APP_BUILD_VER}) 已提交至 App Store Connect（TestFlight 处理通常需要 5–10 分钟）。"
  exit 0
fi

echo "错误：TestFlight 上传失败（退出码 ${UPLOAD_EXIT}）。脱敏错误摘要：" >&2
# 过滤潜在敏感字段（Key ID / Issuer ID / Team ID / 私钥路径 / 邮箱）后再展示关键信息
REDACTED_LOG="${WORK_DIR}/xcodebuild-redacted.log"
sed -E \
  -e "s/${ASC_KEY_ID}/<REDACTED_KEY_ID>/g" \
  -e "s/${ASC_ISSUER_ID}/<REDACTED_ISSUER_ID>/g" \
  -e "s/${TEAM_ID}/<REDACTED_TEAM_ID>/g" \
  -e 's|[^[:space:]]*\.p8|<REDACTED_KEY_PATH>|g' \
  -e 's/[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}/<REDACTED_EMAIL>/g' \
  "${LOG_FILE}" > "${REDACTED_LOG}"

if grep -Eqi 'error:|failed|invalid|denied|expired|missing|unable|EXPORT FAILED' "${REDACTED_LOG}"; then
  grep -Ei 'error:|failed|invalid|denied|expired|missing|unable|warning:|Export Succeeded|EXPORT FAILED' "${REDACTED_LOG}" \
    | tail -n 30 >&2 || true
else
  tail -n 20 "${REDACTED_LOG}" >&2 || true
fi

exit "${UPLOAD_EXIT}"
