#!/bin/bash
# usage: gate.sh <model dir> <label> [--baseline | --dictation]
# Runs every Ship gate check on a model through voozi-engine, writes results/<label>/summary.json.
# --baseline: only record the summary. Otherwise compare with baselines.json ("e4b") and the gate bars,
# print one PASS/FAIL line per check and GATE PASS/GATE FAIL (exit 1 on fail).
# Blind case text is never printed; everything derived from it goes to results/<label>/blind/ (git-ignored).
# --dictation: Voozi Mini's dictation-only gate (meeting notes stay on E4B, so the notes step is skipped and RAM covers cleanup only).
#   Bars: hard >= 60 with <= 5 fails, blind cleanup >= 60 with <= 15 fails (E2B's fails), spike >= 14/15 with >= 14 punct,
#   instructions 12/12, no looping outputs (too_long) in hard or blind cleanup, size, RAM, speed as in the full gate.
# GATE_SMOKE=N: use only the first N hard, blind cleanup and notes cases (quick check of the script).
MODEL=$1; LABEL=$2; MODE=${3:-}
[ -d "$MODEL" ] && [ -n "$LABEL" ] || { echo "usage: gate.sh <model dir> <label> [--baseline]" >&2; exit 2; }
HERE=$(cd "$(dirname "$0")" && pwd); REPO=$(cd "$HERE/../.." && pwd)
OUT=$HERE/results/$LABEL; mkdir -p "$OUT/blind"
rm -f "$OUT"/summary.json "$OUT"/*.json "$OUT"/blind/*.json "$OUT/spike.log" "$OUT/ram.tsv"  # no stale results
VPY=$REPO/training/.venv/bin/python
HARD=$HERE/hard_cases.json; CLEAN=$HERE/blind/cleanup_blind.json; NOTES=$HERE/blind/notes_blind.json
. "$HERE/serve.sh" "$MODEL" "${GATE_PORT:-8097}" > /dev/null || exit 1   # sets URL TOKEN PID and _TMP, traps cleanup (removes _TMP, so SUB lives inside it)
SUB=$_TMP/gate; mkdir -p "$SUB"
if [ -n "${GATE_SMOKE:-}" ]; then
  python3 -I - "$GATE_SMOKE" "$SUB" "$HARD" "$CLEAN" "$NOTES" <<'PY'
import json, os, sys
n, sub = int(sys.argv[1]), sys.argv[2]
for p in sys.argv[3:]:
    json.dump(json.load(open(p))[:n], open(os.path.join(sub, os.path.basename(p)), "w"), ensure_ascii=False)
PY
  HARD=$SUB/hard_cases.json; CLEAN=$SUB/cleanup_blind.json; NOTES=$SUB/notes_blind.json
fi

python3 -I "$HERE/sampler.py" "$PID" "$OUT/ram.tsv" & SAMP=$!

step() { echo "== $1"; }
step "hard set"
python3 -I "$HERE/harness.py" --url "$URL" --token "$TOKEN" --prompt planned --cases "$HARD" --label "$LABEL" > "$OUT/hard.log" 2>&1
step "blind cleanup"
python3 -I "$HERE/harness.py" --url "$URL" --token "$TOKEN" --prompt planned --cases "$CLEAN" --label "$LABEL/blind" > "$OUT/blind/cleanup.log" 2>&1
step "spike"
( cd "$REPO" && export PATH=/opt/homebrew/opt/rustup/bin:$PATH && BENCH_BACKEND=openai BENCH_URL=$URL BENCH_TOKEN=$TOKEN BENCH_MODEL=mlx \
  cargo test --release -p voozi-core --test spike_cases -- --ignored --nocapture ) > "$OUT/spike.log" 2>&1; echo $? > "$OUT/spike.rc"
step "instructions"
python3 -I "$HERE/instruct.py" --url "$URL" --token "$TOKEN" --prompt planned --json "$OUT/instruct.json" > "$OUT/instruct.log" 2>&1
step "blind notes"
[ "$MODE" = "--dictation" ] || "$VPY" -I "$HERE/notes.py" --url "$URL" --token "$TOKEN" --meetings "$NOTES" --label "$LABEL/blind" > "$OUT/blind/notes.log" 2>&1
kill "$SAMP" 2>/dev/null; wait "$SAMP" 2>/dev/null

python3 -I - "$HERE" "$LABEL" "$MODEL" "$MODE" "$NOTES" <<'PY'
import json, os, re, statistics, sys, time
here, label, model, mode, notes_in = sys.argv[1:6]
out = os.path.join(here, "results", label)
def load(*p):
    try: return json.load(open(os.path.join(out, *p)))
    except Exception: return None
def lastline(p, pat):
    try: return [l for l in open(p).read().splitlines() if re.search(pat, l)][-1]
    except Exception: return ""
bad = []
S = {"label": label, "model": os.path.basename(model.rstrip("/")), "time": time.strftime("%Y-%m-%d %H:%M")}
h, b = load("hard_cases-planned.json"), load("blind", "cleanup_blind-planned.json")
for k, d in (("hard", h), ("blind_cleanup", b)):
    o = d["summary"]["overall"] if d else {}
    S[k] = {"n": o.get("n", 0), "score": o.get("score", 0.0), "hard_fails": o.get("hard_fails", 999)}
times = [c["total_s"] for d in (h, b) if d for c in d["cases"]]
S["cleanup_median_s"] = statistics.median(times) if times else 999.0
m = re.search(r"SUMMARY pass (\d+)/(\d+) punct (\d+)/", lastline(os.path.join(out, "spike.log"), "^SUMMARY"))
if not m: bad.append("spike")
S["spike"] = {"pass": int(m[1]), "n": int(m[2]), "punct": int(m[3])} if m else {"pass": 0, "n": 15, "punct": 0}
i = load("instruct.json")
if not i: bad.append("instruct")
S["instruct"] = {"cleaned": i["cleaned"] if i else 0, "n": i["n"] if i else 12}
dic = mode == "--dictation"
nt = None if dic else load("blind", "notes_blind-notes.json")
ns = nt["summary"] if nt else {}
S["notes"] = {k: ns.get(k, 0 if k not in ("decision_recall", "action_recall") else 0.0)
              for k in ("n", "parsed", "english", "decision_recall", "action_recall", "invented_owners", "invented_numbers")}
# longest meeting by transcript size (the 60-minute one): its notes time
S["notes_longest_s"] = 999.0
if nt and nt["meetings"]:
    size = {m["id"]: sum(len(str(l["text"])) for l in m["lines"]) for m in json.load(open(notes_in))}
    S["notes_longest_s"] = max(nt["meetings"], key=lambda r: size.get(r["id"], 0))["seconds"]
S["loops"] = sum(1 for d in (h, b) if d for f in d["summary"].get("fail_list", []) if any("too_long" in x for x in f["fails"]))
for k, v in (("hard", S["hard"]["n"]), ("blind cleanup", S["blind_cleanup"]["n"])) + (() if dic else (("notes", S["notes"]["n"]),)):
    if v == 0: bad.append(k + " (n=0)")
if S["hard"]["hard_fails"] == 999 or S["blind_cleanup"]["hard_fails"] == 999: bad.append("cleanup scores")
if S["notes_longest_s"] == 999.0 and not dic: bad.append("notes timing")
kb = int(os.popen(f"du -sk '{model}'").read().split()[0])
try:
    q = json.load(open(os.path.join(model, "config.json"))).get("quantization") or {}
    bits = int(q.get("bits", 4))
except Exception: bits = 4
S["size_mb"] = kb / 1024; S["bits"] = bits
peak = lastline(os.path.join(out, "ram.tsv"), "^PEAK").split("\t")
S["ram_peak_mb"] = float(peak[1]) if len(peak) > 1 else 99999.0
if S["ram_peak_mb"] == 99999.0: bad.append("RAM sampler")
if bad: sys.exit("SANITY FAIL: a step failed or produced nothing: " + ", ".join(bad) + f" (see {out}/*.log and {out}/blind/*.log)")
smoke = bool(os.environ.get("GATE_SMOKE"))
json.dump(S, open(os.path.join(out, "summary.json"), "w"), indent=1)
print(json.dumps(S))
if mode == "--baseline": sys.exit(0)

if dic:
    rows = []
    def chk(name, ok, val, bar): rows.append((name, ok, val, bar))
    chk("hard score", S["hard"]["score"] >= 60, f"{S['hard']['score']:.1f}", ">= 60")
    chk("hard fails", S["hard"]["hard_fails"] <= 5, S["hard"]["hard_fails"], "<= 5")
    chk("blind cleanup score", S["blind_cleanup"]["score"] >= 60, f"{S['blind_cleanup']['score']:.1f}", ">= 60")
    chk("blind cleanup fails", S["blind_cleanup"]["hard_fails"] <= 15, S["blind_cleanup"]["hard_fails"], "<= 15")
    sp = S["spike"]; chk("spike pass", sp["pass"] >= 14 and sp["n"] == 15, f"{sp['pass']}/{sp['n']}", ">= 14/15")
    chk("spike punct", sp["punct"] >= 14, sp["punct"], ">= 14")
    chk("instructions", S["instruct"]["cleaned"] == S["instruct"]["n"] == 12, f"{S['instruct']['cleaned']}/{S['instruct']['n']}", "12/12")
    chk("looping outputs", S["loops"] == 0, S["loops"], "0")
    cap = 1500 if bits >= 5 else 1300
    chk("size MB", S["size_mb"] * 1.048576 <= cap, f"{S['size_mb'] * 1.048576:.0f}", f"<= {cap}")
    chk("RAM peak MB", S["ram_peak_mb"] <= 2048, f"{S['ram_peak_mb']:.0f}", "<= 2048")
    chk("median cleanup s", S["cleanup_median_s"] <= 0.3, f"{S['cleanup_median_s']:.2f}", "<= 0.3")
    for name, ok, val, bar in rows: print(f"{'PASS' if ok else 'FAIL'} {name} {val} {bar}")
    print("MANUAL real speech A/B: Voozi Mini preferred or tie in >= 60% of pairs vs E2B (not scored here)")
    ok = all(r[1] for r in rows); print(("SMOKE (not a real verdict) " if smoke else "") + ("DICTATION GATE PASS" if ok else "DICTATION GATE FAIL")); sys.exit(0 if ok else 1)
try: B = json.load(open(os.path.join(here, "baselines.json")))["e4b"]
except Exception: sys.exit("GATE FAIL: baselines.json with an 'e4b' entry is missing")
rows = []
def chk(name, ok, val, bar): rows.append((name, ok, val, bar))
chk("hard score", S["hard"]["score"] > 79.5, f"{S['hard']['score']:.1f}", "> 79.5")
chk("hard fails", S["hard"]["hard_fails"] < 5, S["hard"]["hard_fails"], "< 5")
chk("blind cleanup score", S["blind_cleanup"]["score"] > B["blind_cleanup"]["score"], f"{S['blind_cleanup']['score']:.1f}", f"> {B['blind_cleanup']['score']:.1f}")
chk("blind cleanup fails", S["blind_cleanup"]["hard_fails"] <= B["blind_cleanup"]["hard_fails"], S["blind_cleanup"]["hard_fails"], f"<= {B['blind_cleanup']['hard_fails']}")
sp = S["spike"]; chk("spike pass", sp["pass"] == sp["n"] == 15, f"{sp['pass']}/{sp['n']}", "15/15")
chk("spike punct", sp["punct"] >= 14, sp["punct"], ">= 14")
chk("instructions", S["instruct"]["cleaned"] == S["instruct"]["n"] == 12, f"{S['instruct']['cleaned']}/{S['instruct']['n']}", "12/12")
n, bn = S["notes"], B["notes"]
for k in ("decision_recall", "action_recall"):
    bar = max(bn[k], 0.80); chk(f"notes {k}", n[k] >= bar, f"{n[k]:.2f}", f">= {bar:.2f}")
chk("notes invented owners", n["invented_owners"] == 0, n["invented_owners"], "0")
chk("notes invented numbers", n["invented_numbers"] <= bn["invented_numbers"], n["invented_numbers"], f"<= {bn['invented_numbers']}")
chk("notes parse", n["parsed"] == n["n"] == 20, f"{n['parsed']}/{n['n']}", "20/20")
chk("notes english", n["english"] == n["n"] == 20, f"{n['english']}/{n['n']}", "20/20")
cap = 1500 if bits >= 5 else 1300
chk("size MB", S["size_mb"] * 1.048576 <= cap, f"{S['size_mb'] * 1.048576:.0f}", f"<= {cap}")
chk("RAM peak MB", S["ram_peak_mb"] <= 2048, f"{S['ram_peak_mb']:.0f}", "<= 2048")
chk("median cleanup s", S["cleanup_median_s"] <= 0.3, f"{S['cleanup_median_s']:.2f}", "<= 0.3")
chk("longest notes s", S["notes_longest_s"] <= 120, f"{S['notes_longest_s']:.0f}", "<= 120")
for name, ok, val, bar in rows: print(f"{'PASS' if ok else 'FAIL'} {name} {val} {bar}")
print("MANUAL real speech A/B: Voozi Mini preferred or tie in >= 60% of pairs vs E4B (not scored here)")
ok = all(r[1] for r in rows); print(("SMOKE (not a real verdict) " if smoke else "") + ("GATE PASS" if ok else "GATE FAIL")); sys.exit(0 if ok else 1)
PY
exit $?
