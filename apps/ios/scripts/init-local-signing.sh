#!/usr/bin/env bash
# 本机静默初始化 apps/ios/Config/Signing.local.xcconfig（该文件已被 .gitignore 排除）。
# 安全约束：
#   - 仅从本机有效代码签名身份对应的公开 X.509 证书 subject OU 字段读取真实 10 位 Team ID
#     （绝不从 CN 括号中误取个人 ID，也绝不触碰私钥）；
#   - 多团队场景下绝不静默盲选，除非唯一命中或显式指定 --prefer-provisioning 且唯一匹配历史描述文件；
#   - 全程不向终端打印任何 Team ID、邮箱或证书主体文本。
#
# 用法：
#   ./apps/ios/scripts/init-local-signing.sh [--prefer-provisioning] [bundle_prefix] [aps_env]

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
IOS_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
TARGET_FILE="${IOS_DIR}/Config/Signing.local.xcconfig"

PREFER_PROVISIONING=0
POSITIONAL=()
for arg in "$@"; do
  case "$arg" in
    --prefer-provisioning) PREFER_PROVISIONING=1 ;;
    *) POSITIONAL+=("$arg") ;;
  esac
done

BUNDLE_PREFIX="${POSITIONAL[0]:-ai.dweb.cccc}"
APS_ENV="${POSITIONAL[1]:-production}"

python3 - "${TARGET_FILE}" "${BUNDLE_PREFIX}" "${APS_ENV}" "${PREFER_PROVISIONING}" <<'PY'
import os
import plistlib
import re
import subprocess
import sys
from pathlib import Path

target_path = Path(sys.argv[1])
bundle_prefix = sys.argv[2].strip()
aps_env = sys.argv[3].strip()
prefer_provisioning = sys.argv[4] == "1"

if not re.fullmatch(r"[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)+", bundle_prefix):
    print("STATUS=invalid_bundle_prefix")
    sys.exit(2)

if aps_env not in ("development", "production"):
    print("STATUS=invalid_aps_env")
    sys.exit(2)

def valid_team(tid: str) -> bool:
    return bool(re.fullmatch(r"[A-Z0-9]{10}", tid.strip()))

# 1. 读取本机有效 codesigning 身份的 SHA-1 指纹（排除过期/无效证书）
valid_sha1s = set()
try:
    out = subprocess.check_output(
        ["security", "find-identity", "-v", "-p", "codesigning"],
        stderr=subprocess.DEVNULL,
        text=True,
    )
    for line in out.splitlines():
        if any(k in line for k in ("Apple Distribution:", "Developer ID Application:", "Apple Development:", "iPhone Distribution:", "iPhone Developer:")):
            m = re.search(r"\b([0-9A-F]{40})\b", line)
            if m:
                valid_sha1s.add(m.group(1))
except Exception:
    pass

# 2. 按 SHA-1 指纹匹配公开证书 PEM，从 X.509 subject OU 字段提取真实 Team ID
ou_teams = []
if valid_sha1s:
    try:
        pem_dump = subprocess.check_output(
            ["security", "find-certificate", "-a", "-Z", "-p"],
            stderr=subprocess.DEVNULL,
            text=True,
        )
        blocks = re.split(r"(?=SHA-1 hash:\s*[0-9A-F]{40})", pem_dump)
        for block in blocks:
            hm = re.search(r"SHA-1 hash:\s*([0-9A-F]{40})", block)
            if not hm or hm.group(1) not in valid_sha1s:
                continue
            pm = re.search(r"-----BEGIN CERTIFICATE-----.*?-----END CERTIFICATE-----", block, re.S)
            if not pm:
                continue
            subj = subprocess.check_output(
                ["openssl", "x509", "-noout", "-subject", "-nameopt", "RFC2253"],
                input=pm.group(0),
                stderr=subprocess.DEVNULL,
                text=True,
            )
            for om in re.finditer(r"(?:^|[,/ ])OU=([A-Z0-9]{10})(?:[,/ \r\n]|$)", subj):
                tid = om.group(1)
                if valid_team(tid) and tid not in ou_teams:
                    ou_teams.append(tid)
    except Exception:
        pass

# 3. 统计本机有效历史 iOS 描述文件对应的 TeamIdentifier（用于多团队消歧，不输出任何 ID）
prov_teams = set()
for prov_dir in (
    Path.home() / "Library/MobileDevice/Provisioning Profiles",
    Path.home() / "Library/Developer/Xcode/UserData/Provisioning Profiles",
):
    if not prov_dir.is_dir():
        continue
    for prof in prov_dir.glob("*.mobileprovision"):
        try:
            raw = subprocess.check_output(
                ["security", "cms", "-D", "-i", str(prof)],
                stderr=subprocess.DEVNULL,
            )
            plist = plistlib.loads(raw)
            for tid in plist.get("TeamIdentifier", []):
                if isinstance(tid, str) and valid_team(tid):
                    prov_teams.add(tid.strip())
        except Exception:
            continue

if not ou_teams:
    print("STATUS=no_valid_ou_team_found")
    sys.exit(0)

chosen = None
if len(ou_teams) == 1:
    chosen = ou_teams[0]
elif prefer_provisioning:
    matched = [tid for tid in ou_teams if tid in prov_teams]
    if len(matched) == 1:
        chosen = matched[0]

if chosen is None:
    print(f"STATUS=multiple_teams_require_selection OU_TEAMS={len(ou_teams)} PROVISIONING_MATCHES={len([t for t in ou_teams if t in prov_teams])}")
    sys.exit(0)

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

print(f"STATUS=written OU_TEAMS={len(ou_teams)} BUNDLE_PREFIX={bundle_prefix} APS_ENV={aps_env}")
PY
