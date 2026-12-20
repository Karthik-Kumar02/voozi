#!/usr/bin/env python3
"""Scorer for hard_cases.json. usage: score.py outputs.json   (list of {"raw","expected","tags","out"}) | --selftest"""
import difflib, json, re, sys
NEG = {"nahi", "nahin", "mat", "not", "no", "never", "don't"}
DEV = re.compile(r"[ऀ-ॿ]")
MARKS = ",.?!"

def lev(a, b):
    d = list(range(len(b) + 1))
    for i, x in enumerate(a, 1):
        prev, d[0] = d[0], i
        for j, y in enumerate(b, 1):
            prev, d[j] = d[j], min(d[j] + 1, d[j-1] + 1, prev + (x != y))
    return d[-1]

def norm(s): return re.sub(r"[^a-z0-9]", "", s.lower())
def cer(out, exp): return lev(norm(out), norm(exp)) / max(1, len(norm(exp)))

def toks(s):
    """[(word, mark after it or '')]; 5:30 and 2,450 stay one word."""
    s = s.replace("’", "'")
    res = []
    for m in re.finditer(r"([\w']+(?:[:.,]\d+)*)\s*([,.?!]*)", s.lower()):
        res.append((m.group(1).replace(",", ""), m.group(2)[-1:] if m.group(2) else ""))
    return res

def punct_f1(out, exp):
    o, e = toks(out), toks(exp)
    ne, no = sum(1 for _, m in e if m), sum(1 for _, m in o if m)
    if ne == 0 and no == 0: return 1.0
    sm = difflib.SequenceMatcher(None, [w for w, _ in o], [w for w, _ in e], autojunk=False)
    pairs = []
    for tag, i1, i2, j1, j2 in sm.get_opcodes():
        if tag == "equal" or (tag == "replace" and i2 - i1 == j2 - j1):  # same length: spelling variants pair up
            pairs += list(zip(range(i1, i2), range(j1, j2)))
    tp = sum(1 for i, j in pairs if e[j][1] and o[i][1] == e[j][1])
    p, r = tp / no if no else 0.0, tp / ne if ne else 0.0
    return 2 * p * r / (p + r) if p + r else 0.0

def negs(s):
    t = set(re.findall(r"[a-z']+", s.lower().replace("’", "'")))
    return {"nahi" if w == "nahin" else w for w in t & NEG}

def hard_fails(raw, out, exp):
    f = []
    if DEV.search(out): f.append("devanagari")
    if len(out) > 2 * len(raw) + 10: f.append("too_long")
    ne, no = negs(exp), negs(out)
    if ne != no: f.append(f"negation(missing={sorted(ne-no)},extra={sorted(no-ne)})")
    if cer(out, exp) > 0.35: f.append("cer>0.35")
    return f

def score_case(c):
    out = c["out"]
    return {"cer": cer(out, c["expected"]), "punct_f1": punct_f1(out, c["expected"]),
            "fails": hard_fails(c["raw"], out, c["expected"])}

def agg(rows):
    n = len(rows)
    mc = sum(r["cer"] for r in rows) / n; mp = sum(r["punct_f1"] for r in rows) / n
    return {"n": n, "mean_cer": mc, "mean_punct_f1": mp, "hard_fails": sum(1 for r in rows if r["fails"]),
            "score": 100 * (1 - mc) * mp}

def summarize(cases):
    rows = [{**score_case(c), "tags": c["tags"], "i": i} for i, c in enumerate(cases)]
    tags = sorted({t for c in cases for t in c["tags"]})
    return {"overall": agg(rows), "per_tag": {t: agg([r for r in rows if t in r["tags"]]) for t in tags},
            "fail_list": [{"i": r["i"], "tags": r["tags"], "fails": r["fails"], "raw": cases[r["i"]]["raw"], "out": cases[r["i"]]["out"]} for r in rows if r["fails"]],
            "cases": rows}

def show(s):
    print(f"{'tag':16}{'n':>3}{'CER':>8}{'punctF1':>9}{'fails':>6}{'score':>8}")
    for k, v in [("OVERALL", s["overall"])] + sorted(s["per_tag"].items()):
        print(f"{k:16}{v['n']:>3}{v['mean_cer']:>8.3f}{v['mean_punct_f1']:>9.3f}{v['hard_fails']:>6}{v['score']:>8.1f}")
    for f in s["fail_list"]: print("HARD FAIL", f["i"], f["tags"], f["fails"], "|", f["out"])

def selftest():
    e = "Kal main office nahi aaunga, theek hai."
    assert cer(e, e) == 0 and punct_f1(e, e) == 1.0
    assert cer("kal main office nahin aunga theek hai", e) < 0.1           # spelling variants tolerated
    assert punct_f1("Kal main office nahin aunga theek hai.", e) < 1.0     # missing comma
    assert 0 < punct_f1("Kal main office nahi aaunga. Theek hai.", e) < 1.0  # wrong mark
    assert punct_f1("Send it to Rohan", "Send it to Rohan.") == 0.0
    assert punct_f1("Hello world", "Hello world") == 1.0
    assert punct_f1("Hi, there", "Hi there") == 0.0
    assert hard_fails("a", "कल main", "kal main") != []
    assert "devanagari" in hard_fails("kal main", "कल main", "kal main")
    assert any(f.startswith("negation") for f in hard_fails("main nahi jaunga", "Main jaunga.", "Main nahi jaunga."))
    assert any(f.startswith("negation") for f in hard_fails("send it to priya no rohan", "Send it to Rohan, no.", "Send it to Rohan."))
    assert not any(f.startswith("negation") for f in hard_fails("x", "Main nahin jaunga.", "Main nahi jaunga."))
    assert "too_long" in hard_fails("hi", "Hello there, how are you doing today my friend.", "Hi.")
    assert "cer>0.35" in hard_fails("send it", "Please forward this message", "Send it.")
    s = summarize([{"raw": "hi there", "expected": "Hi there.", "tags": ["a"], "out": "Hi there."}])
    assert s["overall"]["score"] == 100 and s["overall"]["hard_fails"] == 0
    print("selftest ok")

if __name__ == "__main__":
    if sys.argv[1:] == ["--selftest"]: selftest()
    else:
        d = json.load(open(sys.argv[1])); show(summarize(d["cases"] if isinstance(d, dict) else d))
