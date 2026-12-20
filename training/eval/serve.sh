#!/bin/bash
# usage: serve.sh <model dir> <port>   (or: . serve.sh <model dir> <port> from another script)
# Clones the model folder (APFS clone), starts voozi-engine (MLX) on it, waits up to 120 s for /health,
# prints "URL=... TOKEN=... PID=...". A trap kills the engine and removes the clone on exit.
SRC=$1; PORT=${2:-8097}
[ -d "$SRC" ] || { echo "model dir not found: $SRC" >&2; return 1 2>/dev/null || exit 1; }
_HERE=$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")" && pwd)
_REPO=$(cd "$_HERE/../.." && pwd)
TOKEN=$(openssl rand -hex 32)
_TMP=$(mktemp -d "${TMPDIR:-/tmp}/voozi-serve.XXXXXX"); PID=
trap '[ -n "$PID" ] && kill "$PID" 2>/dev/null && wait "$PID" 2>/dev/null; rm -rf "$_TMP"' EXIT INT TERM
_CLONE=$_TMP/$(basename "$SRC")
cp -c -R "$SRC" "$_CLONE"
VOOZI_ENGINE_TOKEN=$TOKEN "$_REPO/src-tauri/engines/mac/voozi-engine" --model "$_CLONE" --port "$PORT" --parent-pid $$ > "$_TMP/engine.log" 2>&1 &
PID=$!
for _ in $(seq 1 480); do
  curl -fs "http://127.0.0.1:$PORT/health" >/dev/null 2>&1 && { echo "URL=http://127.0.0.1:$PORT TOKEN=$TOKEN PID=$PID"; URL=http://127.0.0.1:$PORT; return 0 2>/dev/null || { sleep 2147483647 & wait; }; }
  kill -0 "$PID" 2>/dev/null || { echo "ENGINE FAILED" >&2; tail -5 "$_TMP/engine.log" >&2; PID=; return 1 2>/dev/null || exit 1; }
  sleep 0.25
done
echo "ENGINE NOT HEALTHY after 120 s" >&2; return 1 2>/dev/null || exit 1
