#!/bin/sh
# Whole data pipeline, resumable: a stage is skipped when its output exists. Logs to $DATA/run.log.
# Needs Ollama serving gemma4:12b (only for targets and meetings; selfcorrect is scripted) (start it with OLLAMA_NUM_PARALLEL=2 if it allows). About 10 to 12 h.
# usage (from the repo root): sh training/gen/run_all.sh        DATA=other/dir to relocate the outputs
set -eu
REPO=$(cd "$(dirname "$0")/../.." && pwd); cd "$REPO"
DATA=${DATA:-training/data}; mkdir -p "$DATA"
LOG=$DATA/run.log
VPY=training/.venv/bin/python
log() { printf '%s %s\n' "$(date '+%F %T')" "$*" | tee -a "$LOG"; }
stage() { # stage <name> <output-that-marks-it-done> <command...>
  name=$1; out=$2; shift 2
  if [ -s "$out" ]; then log "skip $name ($out exists)"; return; fi
  log "start $name"; "$@" >> "$LOG" 2>&1 || { log "FAILED $name"; exit 1; }
  log "done $name"
}
if [ ! -s "$DATA/cleanup_targets.jsonl" ]; then
  log "start targets"; python3 -I training/gen/cleanup_targets.py --n 6000 --seed 7 --out "$DATA/cleanup_targets.jsonl.part" >> "$LOG" 2>&1 \
    && mv "$DATA/cleanup_targets.jsonl.part" "$DATA/cleanup_targets.jsonl" || { log "FAILED targets"; exit 1; }
  log "done targets"
else log "skip targets"; fi

if [ ! -s "$DATA/meetings.jsonl" ]; then
  log "start meetings"; python3 -I training/gen/notes_realize.py --n 400 --seed 11 --out "$DATA/meetings.jsonl.part" >> "$LOG" 2>&1 \
    && mv "$DATA/meetings.jsonl.part" "$DATA/meetings.jsonl" || { log "FAILED meetings"; exit 1; }
  log "done meetings"
else log "skip meetings"; fi

stage selfcorrect "$DATA/selfcorrect.jsonl" python3 -I training/gen/selfcorrect.py --n 700 --seed 21 --out "$DATA/selfcorrect.jsonl"
if [ ! -s "$DATA/targets_all.jsonl" ]; then cat "$DATA/cleanup_targets.jsonl" "$DATA/selfcorrect.jsonl" > "$DATA/targets_all.jsonl"; fi
stage contamination "$DATA/meetings_clean.jsonl" python3 -I training/gen/contamination.py \
  --targets "$DATA/targets_all.jsonl" --meetings "$DATA/meetings.jsonl" --out-dir "$DATA"
stage build "$DATA/dev.jsonl" "$VPY" -I training/gen/build_dataset.py \
  --targets "$DATA/targets_clean.jsonl" --meetings "$DATA/meetings_clean.jsonl" --out-dir "$DATA"
log "start template check"
"$VPY" -I training/gen/check_template.py "$DATA/train.jsonl" --n 20 >> "$LOG" 2>&1 || { log "FAILED template check"; exit 1; }
"$VPY" -I training/gen/check_template.py "$DATA/dev.jsonl" --n 20 >> "$LOG" 2>&1 || { log "FAILED template check"; exit 1; }
python3 -I training/gen/stats.py --data "$DATA" >> "$LOG" 2>&1
log "ALL DONE; see $DATA/STATS.md"
