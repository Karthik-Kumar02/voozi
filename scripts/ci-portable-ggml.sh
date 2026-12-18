#!/bin/bash
# CI wrapper: run the portable-ggml check; if the (cached) build left no CMake evidence, rebuild
# whisper-rs-sys from scratch and check again. Never passes without evidence.
# Usage: scripts/ci-portable-ggml.sh [target-dir]   (default: target)
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
rc=0
"$here/check-portable-ggml.sh" "$@" || rc=$?
if [ "$rc" != 2 ]; then exit "$rc"; fi
echo "the build cache holds no whisper-rs-sys CMake evidence; rebuilding whisper-rs-sys to produce it"
cargo clean --release -p whisper-rs-sys
cargo build --release -p voozi
rc=0
"$here/check-portable-ggml.sh" "$@" || rc=$?
exit "$rc"
