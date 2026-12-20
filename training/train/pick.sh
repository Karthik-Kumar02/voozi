#!/bin/bash
# usage: pick.sh [run ...]      default: the four runs. Needs training/out/<run>-q4 and training/data/{dev,dev.meta}.jsonl.
# Serves each 4-bit build (eval/serve.sh), scores dev cleanup (harness.py) and dev meetings (notes.py), prints the table.
# Prompts: each dev cleanup case carries the system prompt and user text its row was trained with (prompt kind, profile, dictionary
# hints), and harness.py sends those, so the model is scored on the prompts it was trained on. Not scored: Hindi-mode rows (their
# Devanagari target trips the harness's no-Devanagari hard fail) and casual-profile rows (relaxed-punctuation target).
# dev score = mean(cleanup score, 100 * mean(decision recall, action recall)) - 10 * invented owners (total over dev meetings).
# Overrides: DATA=dir OUT=dir PICK_PORT=n.
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd); TRAIN=$(cd "$HERE/.." && pwd); EVAL=$TRAIN/eval
DATA=${DATA:-$TRAIN/data}; OUT=${OUT:-$TRAIN/out}; PORT=${PICK_PORT:-8097}; VPY=$TRAIN/.venv/bin/python
RUNS=("$@"); [ ${#RUNS[@]} -gt 0 ] || RUNS=(r16-1e4 r16-2e4 r32-1e4 r32-2e4)
CASES=$(mktemp -d "${TMPDIR:-/tmp}/voozi-pick.XXXXXX"); trap 'rm -rf "$CASES"' EXIT
python3 -I "$EVAL/dev_to_cases.py" --data "$DATA" --out "$CASES"
for r in "${RUNS[@]}"; do
  echo "== $r"
  L=$EVAL/results/dev-$r; mkdir -p "$L"
  (
    set +e  # serve.sh's cleanup trap ends with a killed process's status, which errexit would turn into a failure
    . "$EVAL/serve.sh" "$OUT/$r-q4" "$PORT" > /dev/null || exit 1
    python3 -I "$EVAL/harness.py" --url "$URL" --token "$TOKEN" --prompt planned --cases "$CASES/dev_cleanup.json" --label "dev-$r" > "$L/cleanup.log" 2>&1 || exit 1
    "$VPY" -I "$EVAL/notes.py" --url "$URL" --token "$TOKEN" --meetings "$CASES/dev_meetings.json" --label "dev-$r" > "$L/notes.log" 2>&1 || exit 1
  )
done
python3 -I - "$EVAL/results" "${RUNS[@]}" <<'PY'
import json, os, sys
res, runs = sys.argv[1], sys.argv[2:]
rows = []
for r in runs:
    c = json.load(open(os.path.join(res, f"dev-{r}", "dev_cleanup-planned.json")))["summary"]["overall"]
    n = json.load(open(os.path.join(res, f"dev-{r}", "dev_meetings-notes.json")))["summary"]
    notes = 100 * (n["decision_recall"] + n["action_recall"]) / 2
    rows.append((r, c["score"], c["hard_fails"], n["decision_recall"], n["action_recall"], n["invented_owners"],
                 (c["score"] + notes) / 2 - 10 * n["invented_owners"]))
rows.sort(key=lambda x: (-x[-1], x[5]))  # best dev score; fewer invented owners breaks ties
print(f"{'run':10}{'cleanup':>9}{'hardfail':>9}{'dec_rec':>9}{'act_rec':>9}{'inv_own':>8}{'dev':>8}")
for r in rows: print(f"{r[0]:10}{r[1]:>9.1f}{r[2]:>9}{r[3]:>9.2f}{r[4]:>9.2f}{r[5]:>8}{r[6]:>8.1f}")
print("note: Hindi-mode and casual-profile dev cleanup rows are not scored.")
print("WINNER:", rows[0][0])
PY
