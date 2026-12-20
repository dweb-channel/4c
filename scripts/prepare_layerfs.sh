#!/usr/bin/env bash
# Build the private workspace executable on its release host, before building 4C.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
commit=1a8d46c24de70d217fa95e510c85beb2575ecfc6 # LayerFS v2.0.0
out=${1:?usage: prepare_layerfs.sh ABSOLUTE_OUTPUT_DIRECTORY}
[[ "$out" = /* ]] || { echo "Expected an absolute output directory" >&2; exit 1; }
mkdir -p "$out"
work=$(mktemp -d "$out/build.XXXXXXXX")
trap 'rm -rf "$work"' EXIT

git init -q "$work/source"
cd "$work/source"
git fetch --quiet --no-tags --depth=1 https://github.com/Ephemeral-AI-Lab/layerfs.git "$commit"
git checkout --quiet --detach FETCH_HEAD
test "$(git rev-parse HEAD)" = "$commit"

case "$(uname -s):$(uname -m)" in
    Linux:x86_64)
        platform=linux
        target=x86_64-unknown-linux-gnu
        # LayerFS's PostgreSQL client always uses native-tls. Build static
        # libraries from the same verified OpenSSL sources as standalone 4C.
        python3 - "$root/Cargo.lock" "$work" <<'PY'
import hashlib
from pathlib import Path
import sys
import tarfile
import tomllib
from urllib.request import urlopen

lock, work = map(Path, sys.argv[1:])
packages = tomllib.loads(lock.read_text())["package"]
package, = (p for p in packages if p["name"] == "openssl-src")
stem = "openssl-src-" + package["version"]
archive = work / "openssl.crate"
with urlopen(f"https://static.crates.io/crates/openssl-src/{stem}.crate", timeout=120) as response:
    archive.write_bytes(response.read())
if hashlib.sha256(archive.read_bytes()).hexdigest() != package["checksum"]:
    raise SystemExit("openssl-src checksum does not match Cargo.lock")
with tarfile.open(archive) as source:
    source.extractall(work, filter="data")
(work / stem / "openssl").rename(work / "openssl")
PY
        export OPENSSL_DIR="$work/ssl" OPENSSL_STATIC=1
        (
            cd "$work/openssl"
            perl ./Configure linux-x86_64 no-shared no-tests no-module \
                --prefix="$OPENSSL_DIR" --libdir=lib
            make -j"$(nproc)" build_libs
            make install_dev
        )
        test -s "$OPENSSL_DIR/lib/libssl.a"
        test -s "$OPENSSL_DIR/lib/libcrypto.a"
        ;;
    Darwin:arm64)
        platform=macos
        target=aarch64-apple-darwin
        export MACOSX_DEPLOYMENT_TARGET=11.0
        ;;
    *) echo "Unsupported LayerFS release host" >&2; exit 1 ;;
esac

# Cargo must run from this checkout to load its ARM and SQLite settings.
unset RUSTFLAGS CARGO_ENCODED_RUSTFLAGS LAYERFS_BUILD_COMMIT LAYERFS_BUILD_DIRTY
cargo +1.91.0 build --locked --release --target "$target" --target-dir "$work/target" \
    -p layerfs-cli --bin layerfs
binary="$out/layerfs"
install -m 755 "$work/target/$target/release/layerfs" "$binary"
strip "$binary"
if [[ "$platform" == macos ]]; then
    codesign --force --sign - "$binary"
    codesign --verify --strict "$binary"
fi
python3 "$root/scripts/verify_standalone_binary.py" --platform "$platform" "$binary"
"$binary" --version --json | python3 -c '
import json, sys
info = json.load(sys.stdin)
if (info["version"], info["commit"], info["dirty"]) != ("2.0.0", sys.argv[1], False):
    raise SystemExit("Incorrect LayerFS source identity")
' "$commit"
mkdir "$work/smoke"
env -i HOME="$work/smoke" PATH=/usr/bin:/bin LAYERFS_CALLER=owner \
    LAYERFS_ROOT="$work/smoke" "$binary" home init --json
install -m 644 LICENSE "$out/layerfs.LICENSE"
