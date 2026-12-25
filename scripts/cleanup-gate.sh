#!/bin/sh
# usage: scripts/cleanup-gate.sh <model folder>
# Runs the live cleanup checks on one MLX model (Voozi Mini) under each punctuation profile.
# It starts src-tauri/engines/mac/voozi-engine on an APFS clone of the folder (the original is only
# read), and stops it and deletes the clone on any exit, Ctrl-C included.
# Checks: spike_cases, punct_bench, instruct_bench and flips_roman. The spike check is judged from its SUMMARY
# line against the approved Mini bar: pass >= 14/15, and under textbook and natural final
# punctuation >= 14/15. The other checks are judged by exit code.
set -eu
[ $# -eq 1 ] && [ -d "$1" ] || { echo "usage: cleanup-gate.sh <model folder>" >&2; exit 2; }
src=$(cd "$1" && pwd)
cd "$(dirname "$0")/.."
export PATH=/opt/homebrew/opt/rustup/bin:$PATH
url=http://127.0.0.1:8096
if curl -fs "$url/health" >/dev/null 2>&1; then echo "GATE FAIL (port 8096 is already in use)"; exit 1; fi
# Build before the engine starts, so it is not left idle through a compile.
cargo test --release -p voozi-core --test spike_cases --test punct_bench --test instruct_bench --test flips_roman --no-run || { echo "GATE FAIL (build)"; exit 1; }

tmp=$(mktemp -d "${TMPDIR:-/tmp}/voozi-gate.XXXXXX")
pid=
cleanup() {
  if [ -n "$pid" ]; then kill "$pid" 2>/dev/null || :; wait "$pid" 2>/dev/null || :; fi
  rm -rf "$tmp"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' HUP TERM

clone=$tmp/$(basename "$src")
cp -c -R "$src" "$clone"
token=$(openssl rand -hex 32)
VOOZI_ENGINE_TOKEN=$token src-tauri/engines/mac/voozi-engine --model "$clone" --port 8096 --parent-pid $$ >"$tmp/engine.log" 2>&1 &
pid=$!
tries=0
until curl -fs "$url/health" >/dev/null 2>&1; do
  tries=$((tries + 1))
  if ! kill -0 "$pid" 2>/dev/null || [ "$tries" -ge 480 ]; then
    tail -5 "$tmp/engine.log" >&2
    echo "GATE FAIL (engine did not become healthy)"
    exit 1
  fi
  sleep 0.25
done

export BENCH_BACKEND=openai BENCH_URL=$url BENCH_TOKEN=$token BENCH_MODEL=mlx

# check <test> <result tag>: sets rc and line, prints the failed cases and the result line.
check() {
  rc=0
  cargo test --release -p voozi-core --test "$1" -- --ignored --nocapture >"$tmp/$1.log" 2>&1 || rc=$?
  line=$(grep "^$2 " "$tmp/$1.log") || { line=; tail -20 "$tmp/$1.log"; }
  grep -E '(^| )case [0-9]+: (FAIL|MISS)| misses: ' "$tmp/$1.log" || :
  echo "${line:-$2 line missing}"
}

fails=
for profile in textbook natural casual; do
  export BENCH_PROFILE=$profile
  echo "== $profile"
  check spike_cases SUMMARY
  nums=$(printf '%s\n' "$line" | sed -n 's|^SUMMARY pass \([0-9]*\)/15 punct \([0-9]*\)/15 .*|\1 \2|p')
  pass=${nums% *}
  punct=${nums#* }
  [ "${pass:-0}" -ge 14 ] || fails="$fails $profile:spike-pass"
  if [ "$profile" != casual ]; then [ "${punct:-0}" -ge 14 ] || fails="$fails $profile:spike-punct"; fi
  check punct_bench PUNCT
  [ "$rc" -eq 0 ] && [ -n "$line" ] || fails="$fails $profile:punct"
  check instruct_bench INSTRUCT
  [ "$rc" -eq 0 ] && [ -n "$line" ] || fails="$fails $profile:instruct"
  check flips_roman ROMAN
  [ "$rc" -eq 0 ] && [ -n "$line" ] || fails="$fails $profile:roman"
done

if [ -n "$fails" ]; then echo "GATE FAIL (${fails# })"; exit 1; fi
echo "GATE PASS"
