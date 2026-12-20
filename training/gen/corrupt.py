#!/usr/bin/env python3
"""Whisper-style corruption of clean targets (pure, seeded). `python3 -I training/gen/corrupt.py --selftest`.

whisperize(target, rng, lang, dictionary) -> (raw, target_out). The target is never changed:
every corruption only touches the raw side. lang is "en", "hinglish", "hi" or "en-in".
dictionary is a list of {"term": ..., "heard_as": [...]}.
"""
import random, re, sys

CUES_EN = ["no wait", "actually no", "sorry", "I mean", "scratch that"]
CUES_HI = ["nahi nahi", "matlab"]
CUES = CUES_EN + CUES_HI
FILLERS_EN = ["um", "uh", "like", "basically", "you know"]
FILLERS_HI = ["matlab", "yaani", "haan"]
FILLERS_DEVA = ["उम", "मतलब", "यानी", "हाँ"]
NAMES = ["Rahul", "Priya", "Amit", "Neha", "Rohan", "Anjali", "Vikram", "Sneha", "Arjun", "Pooja", "Karan", "Divya", "Manish", "Isha"]
DAYS = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"]
MARKS = ".,?!;:\u0964"
TOKEN = re.compile(r"^(\W*)(\w+)(\W*)$")

def _parts(s):
    return re.split(r"(\s+)", s)  # words at even indexes, whitespace at odd

def lowercase(s):
    return s.lower()

def drop_punct(s, rng):
    """Drop 70 to 100% of trailing marks, misplace 10% of the ones kept (moved to a neighbouring word)."""
    parts = _parts(s)
    idx = [i for i in range(0, len(parts), 2) if parts[i]]
    words, trail = {}, {}
    for i in idx:
        w = parts[i]; t = len(w) - len(w.rstrip(MARKS))
        words[i], trail[i] = (w[:len(w) - t], w[len(w) - t:]) if t else (w, "")
    f = rng.uniform(0.7, 1.0)
    moved = {i: "" for i in idx}
    for n, i in enumerate(idx):
        for ch in trail[i]:
            if rng.random() < f:
                continue
            j = i
            if rng.random() < 0.1 and len(idx) > 1:
                j = idx[n + 1] if n + 1 < len(idx) else idx[n - 1]
            moved[j] += ch
    for i in idx:
        parts[i] = words[i] + moved[i]
    return "".join(parts)

def _protected(s, dictionary):
    spans = []
    for d in dictionary:
        spans += [m.span() for m in re.finditer(r"(?<!\w)" + re.escape(d["term"]) + r"(?!\w)", s, re.I)]
    return spans

def add_fillers(s, rng, lang, dictionary=(), deva=False):
    """Insert 1 to 3 fillers at word gaps; never between two capitalised words or inside a dictionary term."""
    pool = FILLERS_DEVA if deva else FILLERS_EN if lang in ("en", "en-in") else FILLERS_EN + FILLERS_HI
    parts = _parts(s)
    toks = [i for i in range(0, len(parts), 2) if parts[i]]
    prot = _protected(s, dictionary)
    off = 0; offs = {}
    for i, p in enumerate(parts):
        offs[i] = off; off += len(p)
    gaps = []
    for n, i in enumerate(toks):
        if n and parts[toks[n - 1]][-1:] not in MARKS and parts[toks[n - 1]][:1].isupper() and parts[i][:1].isupper():
            continue
        if any(a < offs[i] < b for a, b in prot):
            continue
        gaps.append(i)
    if not gaps:
        return s
    for i in sorted(rng.sample(gaps, min(3, max(1, len(toks) // 12), len(gaps))), reverse=True):
        parts[i] = rng.choice(pool) + (", " if rng.random() < 0.5 else " ") + parts[i]
    return "".join(parts)

def add_self_correction(s, rng, lang):
    """Replace one name, number or weekday Y with "X <cue> Y" (X a different wrong one). Unchanged if none fits."""
    parts = _parts(s)
    cand = []
    for i in range(0, len(parts), 2):
        m = TOKEN.match(parts[i])
        if not m:
            continue
        core = m.group(2)
        prev = parts[i - 2][-1:] if i >= 2 else ""
        if core.isdigit() or core in DAYS or (i >= 2 and prev not in ".?!:" and re.fullmatch(r"[A-Z][a-z]{2,}", core) and not parts[i - 2].endswith("\n")):
            cand.append((i, m))
    if not cand:
        return s
    i, m = rng.choice(cand)
    core = m.group(2)
    if core.isdigit():
        n = int(core)
        x = str(rng.choice([v for v in (n - 3, n - 2, n - 1, n + 1, n + 2, n + 5, n + 10) if v > 0]))
    elif core in DAYS:
        x = rng.choice([d for d in DAYS if d != core])
    else:
        x = rng.choice([n for n in NAMES if n != core])
    cue = rng.choice(CUES_EN if lang in ("en", "en-in") else CUES)
    parts[i] = f"{m.group(1)}{x}, {cue}, {core}{m.group(3)}"
    return "".join(parts)

def mishear(s, rng, dictionary):
    for d in dictionary:
        if d.get("heard_as"):
            h = rng.choice(d["heard_as"])
            s = re.sub(r"(?<!\w)" + re.escape(d["term"]) + r"(?!\w)", h, s, flags=re.I)
    return s

def to_devanagari(roman, deva):
    return deva or roman

def whisperize(target, rng, lang, dictionary, *, deva=None, p_deva=0.7, p_lower=0.5, p_fill=0.5, p_corr=0.15, p_mishear=0.8):
    """Returns (raw, target_out). Hindi items with a Devanagari version use it as raw (p_deva); name and
    dictionary tricks only run on Roman text. target_out is the clean target, untouched."""
    use_deva = lang == "hi" and bool(deva) and rng.random() < p_deva
    s = to_devanagari(target, deva) if use_deva else target
    if not use_deva:
        if rng.random() < p_corr:
            s = add_self_correction(s, rng, lang)
        if dictionary and rng.random() < p_mishear:
            s = mishear(s, rng, dictionary)
    if rng.random() < p_fill:
        s = add_fillers(s, rng, lang, dictionary, use_deva)
    s = drop_punct(s, rng)
    if rng.random() < p_lower:
        s = lowercase(s)
    return s, target

def casual(target):
    """Drop the final full stop of a one-sentence statement; keep ? and ! and multi-sentence text."""
    ends = re.findall(r"[.!?\u0964]+(?=\s|$)", target)
    if len(ends) == 1 and target.rstrip().endswith(".") and not target.rstrip().endswith(".."):
        return target.rstrip()[:-1]
    return target

def selftest():
    NEG = ["nahi", "not", "never", "mat", "don't", "dont", "no"]
    # 1. forced self-correction keeps both names and the target
    for seed in range(200):
        raw, t = whisperize("Send it to Rohan.", random.Random(seed), "en", [], p_corr=1, p_fill=0, p_mishear=0, p_lower=0)
        assert t == "Send it to Rohan.", t
        flat = re.sub(r"[.,?!]", "", raw)
        assert "Rohan" in raw and any(c in flat for c in CUES), raw
        assert any(n in raw for n in NAMES if n != "Rohan"), raw
    # 2. negations in the target are always in the raw
    sents = ["I do not want to go to Rohan's place on Friday.", "Main kal nahi aaunga, 5 baje ka plan cancel hai.",
             "Don't send it to Priya, never ever.", "Yeh mat bhejna Amit ko 12 tak.", "Ask Neha if she is not coming on Monday?"]
    for seed in range(300):
        for s in sents:
            rng = random.Random(seed)
            raw, t = whisperize(s, rng, rng.choice(["en", "hinglish"]), [], p_corr=1, p_fill=1, p_mishear=1)
            assert t == s
            for w in re.findall(r"[\w']+", s.lower()):
                if w in NEG:
                    assert w in re.findall(r"[\w']+", raw.lower()), (s, raw)
    # 3. casual
    assert casual("Kal milte hain.") == "Kal milte hain"
    assert casual("Kya tum aaoge?") == "Kya tum aaoge?"
    assert casual("Done. Sent it.") == "Done. Sent it."
    assert casual("Wow!") == "Wow!"
    assert casual("It costs 3.50 today.") == "It costs 3.50 today"
    # 4. mishear only in raw
    d = [{"term": "Karthik", "heard_as": ["Kartik", "Karthick"]}]
    for seed in range(50):
        raw, t = whisperize("Ask Karthik to call.", random.Random(seed), "en", d, p_corr=0, p_fill=0, p_mishear=1, p_lower=0)
        assert "Karthik" not in raw and (("Kartik" in raw) or ("Karthick" in raw)), raw
        assert t == "Ask Karthik to call."
    # 5. fillers never split a name
    for seed in range(300):
        raw, _ = whisperize("Ask Rohan Sharma to call Kestrel Labs.", random.Random(seed), "en", [], p_corr=0, p_fill=1, p_mishear=0, p_lower=0)
        flat = re.sub(r"[.,?!]", "", raw)
        assert "Rohan Sharma" in flat and "Kestrel Labs" in flat, raw
    d2 = [{"term": "nimbus grid", "heard_as": ["nimbus great"]}]
    for seed in range(200):
        raw, _ = whisperize("we use nimbus grid for every single job we run here today", random.Random(seed), "en", d2, p_corr=0, p_fill=1, p_mishear=0, p_lower=0)
        assert "nimbus grid" in raw, raw
    # 6. punctuation drop: some runs lose every mark, none gain one
    seen_bare = False
    for seed in range(100):
        raw, _ = whisperize("Hello, Rohan. How are you?", random.Random(seed), "en", [], p_corr=0, p_fill=0, p_mishear=0, p_lower=0)
        assert len(re.findall(r"[.,?!]", raw)) <= 3, raw
        seen_bare |= not re.search(r"[.,?!]", raw)
    assert seen_bare
    # 7. Hindi item: Devanagari raw, Roman target
    raw, t = whisperize("Main kal aaunga.", random.Random(1), "hi", [], deva="मैं कल आऊँगा।", p_deva=1, p_fill=0)
    assert re.search("[\u0900-\u097F]", raw) and t == "Main kal aaunga.", (raw, t)
    print("corrupt selftest ok")

if __name__ == "__main__":
    if "--selftest" in sys.argv:
        selftest()
