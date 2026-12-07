#!/usr/bin/env bash
# tools/link-core.sh <core checkout>: build this host against a local checkout of the
# core (patina-lang) instead of the commit Cargo.toml pins, to change both at once.
# Writes `.cargo/config.toml` (ignored) from `.cargo/config.toml.example`, with the
# checkout's path. `tools/link-core.sh --off` removes it.
#
# Cargo.lock records the local crates while the patch is on; restore it
# (`git checkout Cargo.lock`) before committing anything but a bump of the pin
# (`tools/pin-core.sh`).
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
if [ "${1:-}" = --off ]; then
    rm -f "$here/.cargo/config.toml"
    echo "core: the pinned commit"
    exit 0
fi
core=${1:?usage: tools/link-core.sh <core checkout> | --off}
core=$(cd "$core" && pwd)
[ -f "$core/crates/patina-syntax/Cargo.toml" ] || {
    echo "$core is no checkout of patina-lang (no crates/patina-syntax)" >&2
    exit 1
}
# Cargo on Windows reads a drive path (E:/…), not Git Bash's (/e/…).
native=$( (cd "$core" && pwd -W) 2>/dev/null || echo "$core")
sed "s|\"CORE/|\"$native/|" "$here/.cargo/config.toml.example" > "$here/.cargo/config.toml"
echo "core: $core"
