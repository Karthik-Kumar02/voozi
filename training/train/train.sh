#!/bin/bash
# usage: train.sh <name> <rank> <lr>      e.g. train.sh r16-1e4 16 1e-4
# LoRA on the pinned Qwen3-1.7B base into training/runs/<name>/ (adapters, run.yaml, train.log, DONE when finished).
# iters = 3 epochs over train.jsonl at micro-batch 2, grad_accumulation_steps 2 (effective batch 4; batch 4 ran out of Metal memory on long rows; mlx_lm counts iters as micro-batches). Overrides (smoke tests): DATA=dir RUNS=dir ITERS=n BATCH=n BASE=dir.
set -euo pipefail
NAME=${1:?name}; RANK=${2:?rank}; LR=${3:?lr}
HERE=$(cd "$(dirname "$0")" && pwd); TRAIN=$(cd "$HERE/.." && pwd)
DATA=${DATA:-$TRAIN/data}; RUNS=${RUNS:-$TRAIN/runs}; BATCH=${BATCH:-2}
BASE=${BASE:-$(ls -d "${HF_HOME:-$HOME/.cache/huggingface}"/hub/models--Qwen--Qwen3-1.7B/snapshots/70d244cc86ccca08cf5af4e1e306ecf908b1ad5e)}
export HF_HUB_OFFLINE=1
ROWS=$(wc -l < "$DATA/train.jsonl" | tr -d ' ')
ITERS=${ITERS:-$(( (3 * ROWS + BATCH - 1) / BATCH ))}
D=$RUNS/$NAME; rm -rf "$D"; mkdir -p "$D"
sed -e "s|__MODEL__|$BASE|" -e "s|__DATA__|$DATA|" -e "s|__ADAPTER__|$D|" -e "s|__BATCH__|$BATCH|" \
    -e "s|__ITERS__|$ITERS|" -e "s|__LR__|$LR|" -e "s|__RANK__|$RANK|" "$HERE/lora.yaml" > "$D/run.yaml"
echo "$NAME: rank $RANK lr $LR, $ROWS train rows, batch $BATCH, $ITERS iters"
"$TRAIN/.venv/bin/mlx_lm.lora" --config "$D/run.yaml" 2>&1 | tee "$D/train.log"
[ -s "$D/adapters.safetensors" ] && touch "$D/DONE"
