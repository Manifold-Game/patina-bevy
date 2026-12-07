#!/usr/bin/env bash
# tools/pin-core.sh <commit>: pin the core (patina-lang) at <commit>, a full sha: every
# git dependency in Cargo.toml, and the README's links into the core's docs, so the
# docs it points at are the ones the host builds against. Then it updates Cargo.lock
# with the patch off (`tools/link-core.sh --off` first). Commit Cargo.toml, Cargo.lock
# and README.md together.
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
sha=${1:?usage: tools/pin-core.sh <full commit sha of patina-lang>}
case "$sha" in
    *[!0-9a-f]*) echo "$sha is not a commit sha" >&2; exit 1 ;;
esac
[ ${#sha} -eq 40 ] || { echo "give the full 40-character sha: cargo fetches by it" >&2; exit 1; }
[ ! -f "$here/.cargo/config.toml" ] || {
    echo "a local core is linked: run tools/link-core.sh --off first" >&2
    exit 1
}
sed -i -E "s#(git = \"https://github.com/Manifold-Game/patina-lang\", rev = \")[0-9a-f]+\"#\1$sha\"#" "$here/Cargo.toml"
sed -i -E "s#(https://github.com/Manifold-Game/patina-lang/(blob|tree)/)[0-9a-f]{40}#\1$sha#g" "$here/README.md"
(cd "$here" && cargo update --workspace)
grep -c "rev = \"$sha\"" "$here/Cargo.toml"
