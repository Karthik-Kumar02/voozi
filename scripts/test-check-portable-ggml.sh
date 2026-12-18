#!/bin/bash
# Self-test for scripts/check-portable-ggml.sh: builds fake target dirs in both cargo build-dir layouts
# (before 1.100: build/whisper-rs-sys-<hash>/out, since 1.100: build/whisper-rs-sys/<hash>/out) and checks
# the exit codes. No cargo build needed; runs in about a second.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
fail=0

# fake <name> <cache dir under the target> <GGML_NATIVE value>  -> writes a CMakeCache.txt
fake() {
  mkdir -p "$work/$1/$2"
  printf 'GGML_NATIVE:BOOL=%s\nGGML_AVX512:BOOL=OFF\n' "$3" > "$work/$1/$2/CMakeCache.txt"
}
expect() { # <name> <expected exit code>
  local rc=0
  "$here/check-portable-ggml.sh" "$work/$1" > "$work/$1.out" 2>&1 || rc=$?
  if [ "$rc" = "$2" ]; then echo "pass $1 (exit $rc)"; else echo "FAIL $1: wanted exit $2, got $rc"; cat "$work/$1.out"; fail=1; fi
}

fake old-layout-off   release/build/whisper-rs-sys-0123abcd/out/build OFF;  expect old-layout-off 0
fake new-layout-off   release/build/whisper-rs-sys/0123abcd/out/build OFF;  expect new-layout-off 0
fake triple-new-off   aarch64-apple-darwin/release/build/whisper-rs-sys/0123abcd/out/build OFF; expect triple-new-off 0
fake triple-old-off   aarch64-apple-darwin/release/build/whisper-rs-sys-0123abcd/out/build OFF; expect triple-old-off 0
fake old-layout-on    release/build/whisper-rs-sys-0123abcd/out/build ON;   expect old-layout-on 1
fake new-layout-on    release/build/whisper-rs-sys/0123abcd/out/build ON;   expect new-layout-on 1
fake triple-new-on    aarch64-apple-darwin/release/build/whisper-rs-sys/0123abcd/out/build ON; expect triple-new-on 1
# One native build among portable ones must still fail.
fake mixed            release/build/whisper-rs-sys/aaaa/out/build OFF
fake mixed            release/build/whisper-rs-sys/bbbb/out/build ON;       expect mixed 1
# AVX512 on with NATIVE off must fail.
mkdir -p "$work/avx/release/build/whisper-rs-sys/0123abcd/out/build"
printf 'GGML_NATIVE:BOOL=OFF\nGGML_AVX512:BOOL=ON\n' > "$work/avx/release/build/whisper-rs-sys/0123abcd/out/build/CMakeCache.txt"
expect avx 1
# Evidence that must not count: a debug build, another crate, and an empty target dir.
fake debug-only       debug/build/whisper-rs-sys/0123abcd/out/build OFF;    expect debug-only 2
fake other-crate      release/build/other-sys/0123abcd/out/build OFF;       expect other-crate 2
mkdir -p "$work/empty";                                                     expect empty 2
# A native debug build next to a portable release build: only the release one is shipped, so exit 0.
fake debug-native     debug/build/whisper-rs-sys/0123abcd/out/build ON
fake debug-native     release/build/whisper-rs-sys/0123abcd/out/build OFF;  expect debug-native 0
exit "$fail"
