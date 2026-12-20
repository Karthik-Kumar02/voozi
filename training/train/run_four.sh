#!/bin/bash
# The four LoRA runs one after another (about 1 to 2 h each); a run with a DONE file is skipped, an unfinished one restarts.
# After each run its 4-bit build is made too (needed by pick.sh). Launch from anywhere:
#   nohup training/train/run_four.sh > training/runs.log 2>&1 &
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd); TRAIN=$(cd "$HERE/.." && pwd)
for cfg in "r16-1e4 16 1e-4" "r16-2e4 16 2e-4" "r32-1e4 32 1e-4" "r32-2e4 32 2e-4"; do
  set -- $cfg
  [ -e "$TRAIN/runs/$1/DONE" ] && echo "skip train $1" || "$HERE/train.sh" "$@"
  [ -s "$TRAIN/out/$1-q4/LICENSE" ] && echo "skip convert $1" || "$HERE/convert.sh" "$1" 4
done
echo "ALL FOUR DONE"
