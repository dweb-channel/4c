#!/usr/bin/env bash
# Generate the Swift and Kotlin bindings of crates/cccc-client-core.
#
#   scripts/generate_client_core_bindings.sh           write them
#   scripts/generate_client_core_bindings.sh --check   fail if they are out of date
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CRATE="$ROOT/crates/cccc-client-core"
OUTPUT="$CRATE/bindings"

check=0
case "${1:-}" in
  "") ;;
  --check) check=1 ;;
  *)
    echo "usage: scripts/generate_client_core_bindings.sh [--check]" >&2
    exit 2
    ;;
esac

cd "$ROOT"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

# The generator reads the interface from a compiled library, so a mismatch
# between the bindings and the Rust code cannot go unnoticed.
library="$(
  cargo rustc --locked --package cccc-client-core --lib --features mobile \
    --crate-type cdylib --message-format json-render-diagnostics |
    python3 -c '
import json, sys
for line in sys.stdin:
    message = json.loads(line)
    if message["reason"] == "compiler-artifact" and message["target"]["name"] == "cccc_client_core":
        for name in message["filenames"]:
            if name.endswith((".dylib", ".so", ".dll")):
                print(name)
'
)"
test -f "$library"

for language in swift kotlin; do
  # Formatters differ between computers; the plain output does not.
  cargo run --locked --quiet --package cccc-client-core --features bindgen \
    --bin cccc-client-core-bindgen -- \
    generate --language "$language" --no-format --out-dir "$WORK/$language" "$library"
done
find "$WORK" -type f -exec perl -pi -e 's/[ \t]+$//' {} +
find "$WORK" -type f -exec perl -0pi -e 's/\n+\z/\n/' {} +

if [[ "$check" == "1" ]]; then
  if ! diff -r "$OUTPUT" "$WORK" >&2; then
    echo "Bindings are out of date; run scripts/generate_client_core_bindings.sh" >&2
    exit 1
  fi
  echo "OK: client core bindings match the Rust interface"
  exit 0
fi

mkdir -p "$OUTPUT"
for language in swift kotlin; do
  rm -rf "${OUTPUT:?}/$language"
  mv "$WORK/$language" "$OUTPUT/$language"
done
echo "OK: wrote $OUTPUT"
