#!/usr/bin/env bash
# 本机静默初始化 apps/ios/Config/Signing.local.xcconfig（该文件已被 .gitignore 排除）。
# 安全约束：进程内静默解析本机已登录 Xcode/钥匙串中的 10 位 Team ID，绝不向终端打印任何 Team ID、邮箱或证书名。
#
# 用法：
#   ./apps/ios/scripts/init-local-signing.sh [bundle_prefix] [aps_env]
# 示例：
#   ./apps/ios/scripts/init-local-signing.sh ai.dweb.cccc production

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
IOS_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
TARGET_FILE="${IOS_DIR}/Config/Signing.local.xcconfig"
BUNDLE_PREFIX="${1:-ai.dweb.cccc}"
APS_ENV="${2:-production}"

python3 - "${TARGET_FILE}" "${BUNDLE_PREFIX}" "${APS_ENV}" <<'PY'
import os
import plistlib
import re
import subprocess
import sys
from pathlib import Path

target_path = Path(sys.argv[1])
bundle_prefix = sys.argv[2].strip()
aps_env = sys.argv[3].strip()

if not re.fullmatch(r"[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)+", bundle_prefix):
    print("STATUS=invalid_bundle_prefix")
    sys.exit(2)

if aps_env not in ("development", "production"):
    print("STATUS=invalid_aps_env")
    sys.exit(2)

team_ids = []

def add_team(tid: str) -> None:
    tid = tid.strip()
    if re.fullmatch(r"[A-Z0-9]{10}", tid) and tid not in team_ids:
        team_ids.append(tid)

# 1. 优先从本机 codesigning 证书主体括号内提取 10 位 Team ID（不读取私钥，不输出任何身份文本）
try:
    out = subprocess.check_output(
        ["security", "find-identity", "-v", "-p", "codesigning"],
        stderr=subprocess.DEVNULL,
        text=True,
    )
    for line in out.splitlines():
        if any(k in line for k in ("Apple Distribution:", "Developer ID Application:", "Apple Development:", "iPhone Distribution:", "iPhone Developer:")):
            m = re.search(r"\(([A-Z0-9]{10})\)", line)
            if m:
                add_team(m.group(1))
except Exception:
    pass

# 2. 补充从 Xcode 偏好 plist 中读取已登录的 IDEProvisioningTeams（优先非免费团队）
xcode_plist = Path.home() / "Library/Preferences/com.apple.dt.Xcode.plist"
if xcode_plist.is_file():
    try:
        with xcode_plist.open("rb") as f:
            data = plistlib.load(f)
        teams_map = data.get("IDEProvisioningTeams", {})
        if isinstance(teams_map, dict):
            paid = []
            free = []
            for entries in teams_map.values():
                if not isinstance(entries, list):
                    continue
                for item in entries:
                    if not isinstance(item, dict):
                        continue
                    tid = str(item.get("teamID", "")).strip()
                    if not re.fullmatch(r"[A-Z0-9]{10}", tid):
                        continue
                    if item.get("isFreeProvisioningTeam"):
                        free.append(tid)
                    else:
                        paid.append(tid)
            for tid in paid + free:
                add_team(tid)
    except Exception:
        pass

if not team_ids:
    print("STATUS=no_team_found")
    sys.exit(0)

# 若检测到多个 Team，仅当明确只有一个或已按付费分布证书排序取首选时写入并报告数量（不打印任何 ID）
chosen = team_ids[0]
content = (
    "// Auto-generated locally (gitignored). Never commit.\n"
    "CODE_SIGN_STYLE = Automatic\n"
    f"DEVELOPMENT_TEAM = {chosen}\n"
    f"CCCC_BUNDLE_ID_PREFIX = {bundle_prefix}\n"
    f"CCCC_APP_GROUP_ID = group.{bundle_prefix}\n"
    f"CCCC_KEYCHAIN_GROUP_SUFFIX = {bundle_prefix}.shared\n"
    f"CCCC_APS_ENVIRONMENT = {aps_env}\n"
)

target_path.parent.mkdir(parents=True, exist_ok=True)
fd = os.open(str(target_path), os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
with os.fdopen(fd, "w", encoding="utf-8") as f:
    f.write(content)

print(f"STATUS=written TEAMS_DETECTED={len(team_ids)} BUNDLE_PREFIX={bundle_prefix} APS_ENV={aps_env}")
PY
