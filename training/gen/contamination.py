#!/usr/bin/env python3
"""Drop training items that share any 8-word sequence with the eval sets, then near-duplicates in train.
python3 -I training/gen/contamination.py --targets IN.jsonl --meetings IN.jsonl --out-dir training/data
python3 -I training/gen/contamination.py --selftest
Eval sets (hard_cases, spike_cases, instruct cases, the two blind files) are read by code only; only counts are printed."""
import argparse, json, os, sys, unicodedata

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(HERE, "..", ".."))
N = 8

def words(s):
    s = "".join(" " if unicodedata.category(c)[0] in "PS" else c for c in s.lower())
    return s.split()

def grams(s):
    w = words(s)
    return {tuple(w[i:i + N]) for i in range(len(w) - N + 1)}

def strings(o):
    if isinstance(o, str): yield o
    elif isinstance(o, dict):
        for v in o.values(): yield from strings(v)
    elif isinstance(o, (list, tuple)):
        for v in o: yield from strings(v)

def eval_grams():
    """-> (set of 8-grams, number of eval files read)."""
    import ast  # instruct.py runs main() on import, so read its CASES literal instead
    tree = ast.parse(open(os.path.join(REPO, "training", "eval", "instruct.py")).read())
    cases = next(ast.literal_eval(n.value) for n in tree.body if isinstance(n, ast.Assign) and n.targets[0].id == "CASES")
    g, files = grams(" ".join(strings(cases))), 1
    for p in ["training/eval/hard_cases.json", "crates/core/tests/fixtures/spike_cases.json",
              "training/eval/blind/cleanup_blind.json", "training/eval/blind/notes_blind.json"]:
        for s in strings(json.load(open(os.path.join(REPO, p)))):
            g |= grams(s)
        files += 1
    return g, files

def target_text(t): return t["target_roman"] + " " + t.get("target_deva", "")
def meeting_text(m): return " ".join(l["text"] for l in m["lines"])

def key(text): return tuple(words(text)[:N])

def filter_items(items, text_of, ref, dedupe):
    kept, hit, dup, seen = [], 0, 0, set()
    for it in items:
        t = text_of(it)
        if grams(t) & ref:
            hit += 1; continue
        if dedupe:
            k = key(t)
            if k in seen:
                dup += 1; continue
            seen.add(k)
        kept.append(it)
    return kept, hit, dup

def read(p): return [json.loads(l) for l in open(p) if l.strip()]

def run(targets, meetings, out_dir, ref=None):
    ref = eval_grams()[0] if ref is None else ref
    os.makedirs(out_dir, exist_ok=True)
    stats = {}
    for name, path, text_of, dedupe in (("targets", targets, target_text, True), ("meetings", meetings, meeting_text, False)):
        items = read(path)
        kept, hit, dup = filter_items(items, text_of, ref, dedupe)
        with open(os.path.join(out_dir, f"{name}_clean.jsonl"), "w") as f:
            for it in kept: f.write(json.dumps(it, ensure_ascii=False) + "\n")
        stats[name] = {"in": len(items), "kept": len(kept), "eval_overlap": hit, "near_dup": dup}
        print(f"{name}: in {len(items)} kept {len(kept)} dropped eval-overlap {hit} near-duplicate {dup}")
    json.dump(stats, open(os.path.join(out_dir, "contamination.json"), "w"))
    return stats

def selftest():
    import tempfile
    assert words("Hello, World! It's 5-6.") == ["hello", "world", "it", "s", "5", "6"]
    assert words("मैं कल, आऊँगा।") == ["मैं", "कल", "आऊँगा"]
    ref = grams("please send the quarterly budget report to the finance team today")
    assert len(ref) == 4
    t = lambda s: {"target_roman": s}
    items = [t("Please, send the quarterly budget report to the finance team."),  # shares 8 words
             t("Please send the quarterly budget report to finance."),            # 7 in a row only, kept
             t("One two three four five six seven eight nine."),
             t("One two three four five six seven eight ten."),                    # same first 8 words, dropped
             t("ok"), t("ok again")]
    kept, hit, dup = filter_items(items, target_text, ref, True)
    assert (hit, dup, len(kept)) == (1, 1, 4), (hit, dup, len(kept))
    with tempfile.TemporaryDirectory() as d:
        a, b = os.path.join(d, "a.jsonl"), os.path.join(d, "b.jsonl")
        open(a, "w").write("".join(json.dumps(i) + "\n" for i in items))
        m = {"id": "m", "lines": [{"text": "we should send the quarterly budget report to the finance team"}]}
        open(b, "w").write(json.dumps(m) + "\n" + json.dumps({"id": "n", "lines": [{"text": "hello there"}]}) + "\n")
        s = run(a, b, d, ref)
        assert s["targets"]["kept"] == 4 and s["meetings"]["kept"] == 1 and s["meetings"]["eval_overlap"] == 1
    g, files = eval_grams()  # real eval files, counts only
    assert files == 5 and len(g) > 100
    print(f"contamination selftest ok ({len(g)} eval 8-grams from {files} sources)")

if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--targets"); ap.add_argument("--meetings"); ap.add_argument("--out-dir", default="training/data")
    ap.add_argument("--selftest", action="store_true")
    a = ap.parse_args()
    selftest() if a.selftest else run(a.targets, a.meetings, a.out_dir)
