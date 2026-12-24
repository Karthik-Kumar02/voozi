#!/usr/bin/env python3
"""Clean dictation targets written by the local teacher (gemma4:12b only; no Claude text, no user text).
python3 -I training/gen/cleanup_targets.py --n 6000 --seed 7 --out training/data/cleanup_targets.jsonl
python3 -I training/gen/cleanup_targets.py --selftest     (fake teacher, no Ollama)
Each line: {id, topic, kind, lang, target_roman, target_deva?}. lang is en, hinglish, hi or en-in."""
import argparse, json, math, os, random, re, sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)  # -I drops the script dir from sys.path
import teacher

KINDS = [("statement", 45), ("multi-sentence", 15), ("question", 12), ("instruction", 15), ("list", 5), ("long run-on", 5), ("tiny", 3)]
LANGS = [("en", 40), ("hinglish", 25), ("hi", 25), ("en-in", 10)]
BATCH = 5

KIND_TEXT = {
    "statement": "one plain statement each",
    "multi-sentence": "two to four sentences each",
    "question": "one question each",
    "instruction": 'an instruction to an assistant or colleague each (for example "can you make this shorter")',
    "list": "a short list dictated in one go (three to five items, in a sentence or as separate lines) each",
    "long run-on": "a long run-on of 30 to 80 words each, spoken in one breath",
    "tiny": 'one to three words each (for example "ok" or "haan theek hai")',
}
LANG_TEXT = {
    "en": "English.",
    "hinglish": 'Roman Hinglish (Hindi written in Roman letters mixed with English), with natural chat spelling ("nahi", "kya", "main kal aaunga").',
    "hi": 'Hindi written in Roman letters as natural chat Hinglish ("nahi", "kya", "main kal aaunga"), with its Devanagari version in "deva".',
    "en-in": "English that mentions Indian names of people, places or foods.",
}
DASH = re.compile("[\u2014\u2013]|--| - ")
DEVA = re.compile("[\u0900-\u097F]")

def prompt(topic, kind, lang, n, terms):
    p = (f"Write {n} varied things a person dictates on a computer about: {topic}.\n"
         f"Each one is {KIND_TEXT[kind]}.\nLanguage: {LANG_TEXT[lang]}\n"
         "Use textbook punctuation (capital letters, commas, and an end mark). Never use em dashes or en dashes. "
         "Write them as the person would say them, not as a description.\n")
    if terms:
        p += f"Where it fits, work in one or two of these names or brands exactly as spelled: {', '.join(terms)}.\n"
    p += 'Answer with JSON only: {"items": [{"text": "...", "deva": "..."}]}. '
    p += '"deva" is the same text in Devanagari script' + (' and is required.' if lang == "hi" else '; leave it "" for other languages.')
    return p

def valid(it, lang):
    """The brief's drop rules: a dash, Devanagari in text, a Latin-only deva, over 100 words."""
    if not isinstance(it, dict):
        return None
    t = it.get("text")
    if not isinstance(t, str) or not t.strip():
        return None
    t = t.strip()
    if DASH.search(t) or DEVA.search(t) or len(t.split()) > 100:
        return None
    rec = {"target_roman": t}
    if lang == "hi":
        d = it.get("deva")
        if not isinstance(d, str) or not DEVA.search(d) or DASH.search(d) or len(d.split()) > 100:
            return None
        rec["target_deva"] = d.strip()
    return rec

def pick(rng, table):
    return rng.choices([k for k, _ in table], [w for _, w in table])[0]

def generate(n, seed, ask=teacher.ask, topics=None, dictionary=None, max_calls=None):
    rng = random.Random(seed)
    topics = topics or json.load(open(os.path.join(HERE, "topics.json")))
    dictionary = dictionary or json.load(open(os.path.join(HERE, "dictionary.json")))
    out, seen, calls = [], set(), 0
    max_calls = max_calls or math.ceil(n / BATCH) * 3
    while len(out) < n and calls < max_calls:
        calls += 1
        topic, kind, lang = rng.choice(topics), pick(rng, KINDS), pick(rng, LANGS)
        terms = [d["term"] for d in rng.sample(dictionary, 2)] if rng.random() < 0.3 else []
        try:
            items = ask(prompt(topic, kind, lang, BATCH, terms), temperature=0.9, json_mode=True).get("items", [])
        except Exception as e:
            print(f"call {calls} failed: {e}", file=sys.stderr)
            continue
        for it in items if isinstance(items, list) else []:
            rec = valid(it, lang)
            if rec and rec["target_roman"] not in seen and len(out) < n:
                seen.add(rec["target_roman"])
                out.append({"id": f"ct{len(out):05d}", "topic": topic, "kind": kind, "lang": lang, **rec})
    return out

def selftest():
    good = {"text": "Can you move the call to Friday?", "deva": ""}
    hi = {"text": "Main kal nahi aaunga.", "deva": "\u092e\u0948\u0902 \u0915\u0932 \u0928\u0939\u0940\u0902 \u0906\u090a\u0902\u0917\u093e\u0964"}
    assert valid(good, "en") and "target_deva" not in valid(good, "en")
    assert valid(hi, "hi")["target_deva"].startswith("\u092e")
    assert not valid({"text": "Fine \u2014 see you."}, "en") and not valid({"text": "Fine \u2013 see you."}, "en")
    assert not valid({"text": "\u0928\u092e\u0938\u094d\u0924\u0947 sir"}, "en")
    assert not valid({"text": "Main aaunga.", "deva": "Main aaunga."}, "hi") and not valid({"text": "Main aaunga."}, "hi")
    assert not valid({"text": "word " * 101}, "en") and valid({"text": "word " * 100}, "en")
    assert prompt("t", "tiny", "hinglish", 5, [])  # builds
    seen = []
    def fake(p, temperature=0.9, json_mode=True):
        seen.append(p)
        k = len(seen)
        return {"items": [good | {"text": f"Item {k} {i}."} for i in range(5)] + [{"text": "Bad \u2014 dash."}]}
    r = generate(23, 7, ask=fake)
    assert len(r) == 23 and len({x["id"] for x in r}) == 23 and len({x["target_roman"] for x in r}) == 23
    assert all(x["lang"] != "hi" or "target_deva" in x for x in r)
    assert generate(5, 1, ask=lambda *a, **k: (_ for _ in ()).throw(RuntimeError("down")), max_calls=3) == []
    print("cleanup_targets selftest ok")

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--n", type=int, default=6000)
    ap.add_argument("--seed", type=int, default=7)
    ap.add_argument("--out", default="training/data/cleanup_targets.jsonl")
    ap.add_argument("--selftest", action="store_true")
    a = ap.parse_args()
    if a.selftest:
        return selftest()
    rows = generate(a.n, a.seed)
    os.makedirs(os.path.dirname(os.path.abspath(a.out)), exist_ok=True)
    with open(a.out, "w") as f:
        for r in rows:
            f.write(json.dumps(r, ensure_ascii=False) + "\n")
    print(f"wrote {len(rows)} of {a.n} to {a.out}")

if __name__ == "__main__":
    main()
