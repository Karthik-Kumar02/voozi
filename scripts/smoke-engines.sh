#!/bin/sh
# CI smoke test (spec section 5): start the helper bundled inside the built app and fail if it does not
# launch, so a broken or blocked helper never ships.
# Usage: scripts/smoke-engines.sh <engines dir of the built app>
#   <Voozi.app>/Contents/Resources/engines (CI mounts the release DMG for this)
set -eu
dir=$1
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
# A missing model folder must give exit code 2: proof the helper launches and macOS does not block it.
set +e
VOOZI_ENGINE_TOKEN=0000000000000000000000000000000000000000000000000000000000000000 \
  "$dir/mac/voozi-engine" --model "$tmp/missing" --port 8095 --parent-pid $$
code=$?
set -e
[ "$code" = 2 ] || { echo "voozi-engine exited $code, expected 2" >&2; exit 1; }
echo "voozi-engine ok"
[ -n "$(find "$dir/mac" -name '*.metallib' | head -n 1)" ] || { echo "no .metallib under $dir/mac" >&2; exit 1; }
echo "metallib ok"
