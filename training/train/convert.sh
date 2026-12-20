#!/bin/bash
# usage: convert.sh <run> <bits>      e.g. convert.sh r16-1e4 4
# Fuses training/runs/<run> into the base (training/out/<run>-fused), then quantizes it to training/out/<run>-q<bits>
# (group size 64) and copies the base's Apache-2.0 LICENSE in. Overrides: RUNS=dir OUT=dir BASE=dir.
set -euo pipefail
RUN=${1:?run}; BITS=${2:?bits}
TRAIN=$(cd "$(dirname "$0")/.." && pwd); RUNS=${RUNS:-$TRAIN/runs}; OUT=${OUT:-$TRAIN/out}
BASE=${BASE:-$(ls -d "${HF_HOME:-$HOME/.cache/huggingface}"/hub/models--Qwen--Qwen3-1.7B/snapshots/70d244cc86ccca08cf5af4e1e306ecf908b1ad5e)}
export HF_HUB_OFFLINE=1
[ -s "$RUNS/$RUN/adapters.safetensors" ] || { echo "no adapter in $RUNS/$RUN" >&2; exit 1; }
mkdir -p "$OUT"; rm -rf "$OUT/$RUN-fused" "$OUT/$RUN-q$BITS"
"$TRAIN/.venv/bin/mlx_lm.fuse" --model "$BASE" --adapter-path "$RUNS/$RUN" --save-path "$OUT/$RUN-fused"
"$TRAIN/.venv/bin/mlx_lm.convert" --hf-path "$OUT/$RUN-fused" --mlx-path "$OUT/$RUN-q$BITS" -q --q-bits "$BITS" --q-group-size 64
cp -L "$BASE/LICENSE" "$OUT/$RUN-q$BITS/LICENSE"
echo "built $OUT/$RUN-q$BITS"
