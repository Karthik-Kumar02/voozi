#!/usr/bin/env python3
"""Turn the dev split into the harness / notes eval formats. Never reads the blind sets.
python3 -I training/eval/dev_to_cases.py --data training/data --out DIR   -> DIR/dev_cleanup.json, DIR/dev_meetings.json
python3 -I training/eval/dev_to_cases.py --selftest
Cleanup: dev cleanup rows become {raw, expected, tags, system, user}. system and user are the row's own system prompt and user
message, exactly as it was trained (per-row prompt kind, profile and dictionary hints), and harness.py sends those instead of its
fixed planned prompt (whose dictionary and punctuation lines differ from every trained row). Not scored: Hindi-mode rows (the
Devanagari target trips the harness's no-Devanagari hard fail) and casual-profile rows (relaxed-punctuation target).
Meetings: the dev meeting ids are looked up in meetings_clean.jsonl (full record with gold decisions and actions)."""
import argparse, json, os, re, sys, tempfile

def read(p): return [json.loads(l) for l in open(p) if l.strip()]

def convert(dev, meta, meetings):
    cases = []
    for row, m in zip(dev, meta):
        if m["job"] != "cleanup" or m["mode"] == "hindi" or m["profile"] == "casual": continue
        system, user, asst = (x["content"] for x in row["messages"])
        raw = re.sub(r"^<transcript>\s*|\s*</transcript>$", "", user).strip()
        exp = re.sub(r"^<think>.*?</think>\s*", "", asst, flags=re.S).strip()
        cases.append({"raw": raw, "expected": exp, "tags": [m["lang"]], "system": system, "user": user})
    ids = {m["id"] for m in meta if m["job"] != "cleanup"}
    meets = [m for m in meetings if m["id"] in ids]
    assert len(meets) == len(ids), f"{len(ids) - len(meets)} dev meetings missing from meetings_clean.jsonl"
    return cases, meets

def selftest():
    row = lambda u, a: {"messages": [{"role": "system", "content": "SYS"}, {"role": "user", "content": u}, {"role": "assistant", "content": a}]}
    mt = lambda **k: {"id": "x", "job": "cleanup", "lang": "en", "mode": "auto", "profile": "natural", **k}
    dev = [row("<transcript>um hi there</transcript>", "<think>\n\n</think>\n\nHi there."), row("plain", "Plain."),
           row("a", "A."), row("b", "B."), row("c", "C")]
    meta = [mt(), mt(lang="hinglish"), mt(mode="hindi"), mt(profile="casual"), mt(id="meet-1", job="notes-part")]
    cases, meets = convert(dev, meta, [{"id": "meet-1", "lines": []}, {"id": "meet-2", "lines": []}])
    assert cases == [{"raw": "um hi there", "expected": "Hi there.", "tags": ["en"], "system": "SYS", "user": "<transcript>um hi there</transcript>"},
                     {"raw": "plain", "expected": "Plain.", "tags": ["hinglish"], "system": "SYS", "user": "plain"}], cases
    assert [m["id"] for m in meets] == ["meet-1"]
    try: convert(dev, meta, []); assert False
    except AssertionError as e: assert "missing" in str(e)
    print("dev_to_cases selftest ok")

if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--data", default="training/data"); ap.add_argument("--out"); ap.add_argument("--selftest", action="store_true")
    a = ap.parse_args()
    if a.selftest: sys.exit(selftest())
    cases, meets = convert(read(f"{a.data}/dev.jsonl"), read(f"{a.data}/dev.meta.jsonl"), read(f"{a.data}/meetings_clean.jsonl"))
    os.makedirs(a.out, exist_ok=True)
    json.dump(cases, open(f"{a.out}/dev_cleanup.json", "w"), ensure_ascii=False)
    json.dump(meets, open(f"{a.out}/dev_meetings.json", "w"), ensure_ascii=False)
    print(f"dev cleanup cases: {len(cases)}, dev meetings: {len(meets)}")
