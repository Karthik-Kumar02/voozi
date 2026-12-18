#!/bin/bash
# CI check: fail if ggml (Whisper) was built for the build machine's CPU, since a native build crashes
# with an illegal instruction on CPUs that lack those instructions (see .cargo/config.toml).
# Usage: scripts/check-portable-ggml.sh [target-dir]   (default: target)
# Only release builds count: a debug build from cargo test never stands in for the shipped one.
# Exit codes: 0 all builds portable; 1 a native (non-portable) build was found; 2 no CMakeCache.txt found,
# so nothing was checked (scripts/ci-portable-ggml.sh rebuilds and re-checks in that case).
set -euo pipefail
shopt -s nullglob
failed=0
checked=0
for f in "${1:-target}"/release/build/whisper-rs-sys-*/out/build/CMakeCache.txt "${1:-target}"/*/release/build/whisper-rs-sys-*/out/build/CMakeCache.txt; do
  checked=1
  if grep -q '^GGML_NATIVE:BOOL=OFF$' "$f" && grep -q '^GGML_AVX512:BOOL=OFF$' "$f"; then
    echo "ok $f"
  else
    echo "NATIVE BUILD $f"
    failed=1
  fi
done
if [ "$checked" = 0 ]; then
  echo "no whisper-rs-sys CMakeCache.txt found, nothing was checked"
  exit 2
fi
exit "$failed"
