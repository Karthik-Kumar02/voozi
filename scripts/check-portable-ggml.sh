#!/bin/bash
# CI check: fail if ggml (Whisper) was built for the build machine's CPU, since a native build crashes
# with an illegal instruction on CPUs that lack those instructions (see .cargo/config.toml).
# Usage: scripts/check-portable-ggml.sh [target-dir]   (default: target)
# Only release builds count: a debug build from cargo test never stands in for the shipped one.
# Exit codes: 0 all builds portable; 1 a native (non-portable) build was found; 2 no CMakeCache.txt found,
# so nothing was checked (scripts/ci-portable-ggml.sh rebuilds and re-checks in that case).
set -euo pipefail
dir="${1:-target}"
failed=0
checked=0
# find, not fixed globs: cargo 1.100 moved the build script output dir from build/whisper-rs-sys-<hash>/out
# to build/whisper-rs-sys/<hash>/out, and a --target build adds a <triple>/ level. Matching on
# release/build/whisper-rs-sys*/out/build keeps both layouts in and debug builds out.
while IFS= read -r -d '' f; do
  checked=1
  if grep -q '^GGML_NATIVE:BOOL=OFF$' "$f" && grep -q '^GGML_AVX512:BOOL=OFF$' "$f"; then
    echo "ok $f"
  else
    echo "NATIVE BUILD $f"
    failed=1
  fi
done < <(find "$dir" -type f -path '*/release/build/whisper-rs-sys*/out/build/CMakeCache.txt' -print0 2>/dev/null | sort -z)
if [ "$checked" = 0 ]; then
  echo "no whisper-rs-sys CMakeCache.txt found, nothing was checked"
  # Diagnostics for the next person: where did the CMake caches go?
  echo "searched: $dir   CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-unset}   CARGO_BUILD_BUILD_DIR=${CARGO_BUILD_BUILD_DIR:-unset}"
  find "$dir" -name CMakeCache.txt -path '*whisper*' 2>/dev/null | head -20 | sed 's/^/found elsewhere: /' || true
  exit 2
fi
exit "$failed"
