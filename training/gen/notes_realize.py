#!/usr/bin/env python3
"""Realize meeting plans as transcripts, written by the local teacher (gemma4:12b only).
python3 -I training/gen/notes_realize.py --n 400 --seed 11 --out training/data/meetings.jsonl
python3 -I training/gen/notes_realize.py --selftest     (fake teacher, no Ollama)
Each line: {id, language, title, speakers, lines: [{t, speaker, text}], parts: [{start, end, gold}], gold: {decisions, actions, notes}}.
parts[i] slices lines[start:end]; parts[i].gold is the PART_PROMPT layout, gold.notes the NOTES_PROMPT layout."""
import argparse, json, os, random, re, sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)  # -I drops the script dir from sys.path
import teacher, notes_plans

TRIES = 3
MIN_LINES, MAX_LINES = 30, 120
DEVA = re.compile("[\u0900-\u097F]")
DASH = re.compile("[\u2014\u2013]")
LANG_TEXT = {
    "en": "English, as people speak at an Indian office.",
    "hinglish": "Roman Hinglish: Hindi written in Roman letters mixed with English, natural chat spelling "
                '("nahi", "kal tak", "theek hai"). No Devanagari script at all.',
    "hi": "Hindi in Devanagari script. Keep the speaker names and the English key words listed below in Latin letters, "
          "exactly as spelled. Every line is mostly Devanagari.",
}

def prompt(plan, i, part):
    n, f = len(plan["parts"]), part["facts"]
    p = (f"Write part {i + 1} of {n} of a transcript of a team meeting, loosely about: {plan['subject']}.\n"
         f"Language: {LANG_TEXT[plan['language']]}\n"
         f"Speakers (everyone speaks several times): {', '.join(plan['speakers'])}.\n"
         f"Write {MIN_LINES + 10} to {MAX_LINES - 40} lines, one per line, exactly like: [MM:SS] Name: what they say\n"
         "Natural talk: short replies, questions, small digressions, filler, interruptions. Spoken style, not minutes.\n"
         "Everything below must be spoken clearly enough that a note taker could write it down.\n")
    if f["topics"]:
        p += (f"Discuss these topics: {'; '.join(f['topics'])}. "
              f"Say these words exactly: {', '.join(f['topic_terms'])}.\n")
    for d in f["decisions"]:
        p += f"The group clearly agrees and decides: {d['text']}. Say these words exactly: {', '.join(d['terms'])}.\n"
    for a in f["actions"]:
        p += (f"{a['owner']} is clearly given the task, or takes it on, by name: {a['task']}. "
              f"Say these words exactly: {', '.join(a['terms'])}.\n")
    for r, k in zip(part["rejected"], part["rejected_terms"]):
        p += f"Someone proposes this and the group rejects it, so it is NOT a decision: {r}. Say this word exactly: {k}.\n"
    p += "Write numbers as digits without commas. Do not add any other decision or task beyond those listed.\n"
    p += "Do not write a title, a summary or notes. " + ("This continues a meeting already in progress, so no greeting. " if i else "") \
         + ("The meeting goes on after this part, so do not wrap up or say goodbye. " if i < n - 1 else "")
    return p + "Output only the transcript lines."

_LINE = re.compile(r"^\W*(?:\[?\d{1,3}:\d{2}\]?\s*)?\**([^\W\d][^:\n]{0,30}?)\**\s*:\s*(.+)$")

def parse_lines(reply, speakers):
    """Teacher text -> [{speaker, text}]. Its timestamps are ignored (stamped later); unknown speakers and chatter are dropped."""
    canon = {s.lower(): s for s in speakers}
    out = []
    for raw in reply.splitlines():
        m = _LINE.match(raw.strip())
        if m and m.group(1).strip().lower() in canon:
            text = DASH.sub(",", m.group(2).strip().strip("*").strip())
            if text: out.append({"speaker": canon[m.group(1).strip().lower()], "text": text})
    return out

def check_part(part_lines, part_plan):
    """-> list of problems; empty means the part is good. part_plan is a plan part (it carries speakers and language)."""
    bad, f = [], part_plan["facts"]
    texts = [l["text"] for l in part_lines]
    blob = "\n".join(texts).lower()
    if not MIN_LINES <= len(part_lines) <= MAX_LINES: bad.append(f"{len(part_lines)} lines")
    spoke = {l["speaker"] for l in part_lines}
    bad += [f"speaker {s} silent" for s in part_plan["speakers"] if s not in spoke]
    bad += [f"topic term {t!r}" for t in f.get("topic_terms", []) if t.lower() not in blob]
    bad += [f"rejected term {t!r}" for t in part_plan.get("rejected_terms", []) if t.lower() not in blob]
    for d in f["decisions"]:
        bad += [f"decision term {t!r}" for t in d["terms"] if t.lower() not in blob]
    for a in f["actions"]:
        bad += [f"action term {t!r}" for t in a["terms"] if t.lower() not in blob]
        named = any(a["owner"].lower() in t.lower() for t in texts)
        owned = any(l["speaker"] == a["owner"] and any(t.lower() in l["text"].lower() for t in a["terms"]) for l in part_lines)
        if a["owner"] not in spoke or not (named or owned): bad.append(f"action owner {a['owner']}")
    deva = sum(bool(DEVA.search(t)) for t in texts)
    if part_plan["language"] == "hi":
        if deva < 0.6 * len(texts): bad.append("not Devanagari")
    elif deva: bad.append("Devanagari in a Roman language")
    return bad

def realize(plan, ask=None, log=lambda *a: None):
    """-> meeting record, or None when a part fails TRIES times. ask(prompt) -> str."""
    ask = ask or (lambda p: teacher.ask(p, json_mode=False))
    lines, parts, clock = [], [], 0
    rng = random.Random(plan["id"])
    for i, part in enumerate(plan["parts"]):
        for attempt in range(TRIES):
            got = parse_lines(ask(prompt(plan, i, part)), plan["speakers"])
            bad = check_part(got, part)
            if not bad: break
            log(f"{plan['id']} part {i + 1} try {attempt + 1}: {bad[:3]}")
        else:
            return None
        start = len(lines)
        for l in got:
            clock += rng.randint(4, 25)
            lines.append({"t": "%02d:%02d" % divmod(clock, 60), **l})
        parts.append({"start": start, "end": len(lines), "gold": notes_plans.gold_part_facts(part)})
    return {"id": plan["id"], "language": plan["language"], "title": plan["title"], "speakers": plan["speakers"],
            "lines": lines, "parts": parts,
            "gold": {"decisions": [d for p in plan["parts"] for d in p["facts"]["decisions"]],
                     "actions": [a for p in plan["parts"] for a in p["facts"]["actions"]],
                     "notes": notes_plans.gold_notes(plan)}}

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--n", type=int, required=True); ap.add_argument("--seed", type=int, default=11)
    ap.add_argument("--out", required=True)
    a = ap.parse_args()
    topics = json.load(open(os.path.join(HERE, "topics.json")))
    rng = random.Random(a.seed)
    os.makedirs(os.path.dirname(os.path.abspath(a.out)), exist_ok=True)
    kept = 0
    with open(a.out, "w") as f:
        for i in range(a.n):
            plan = notes_plans.make_plan(rng, topics)
            plan["id"] = f"meet-{a.seed}-{i:04d}"
            m = realize(plan, log=lambda s: print(s, file=sys.stderr))
            if m:
                f.write(json.dumps(m, ensure_ascii=False) + "\n"); f.flush(); kept += 1
            print(f"{plan['id']} {plan['language']} parts={len(plan['parts'])} {'ok' if m else 'dropped'}", flush=True)
    print(f"kept {kept} of {a.n}")

def selftest():
    topics = ["planning"]
    plans = [notes_plans.make_plan(random.Random(s), topics) for s in range(60)]
    def good_lines(plan, part, lang=None):
        f, ls = part["facts"], []
        for k in range(36):
            ls.append(f"{plan['speakers'][k % len(plan['speakers'])]}: okay point {k}")
        ls.append(f"{plan['speakers'][0]}: we also talked about " + " and ".join(f["topic_terms"]))
        for r in part["rejected_terms"]: ls.append(f"{plan['speakers'][0]}: someone said {r} but no")
        for d in f["decisions"]: ls.append(f"{plan['speakers'][0]}: we agreed, {d['text']}")
        for x in f["actions"]: ls.append(f"{plan['speakers'][0]}: {x['owner']}, please {x['task']}")
        if lang == "hi": ls = [l + " \u0920\u0940\u0915 \u0939\u0948" for l in ls]
        return "[00:00] " + "\n[00:00] ".join(ls)
    # check_part on a rich plan: every flag
    plan = next(p for p in plans if p["language"] == "en" and any(x["facts"]["decisions"] and x["facts"]["actions"] for x in p["parts"]))
    part = next(x for x in plan["parts"] if x["facts"]["decisions"] and x["facts"]["actions"])
    ok = parse_lines(good_lines(plan, part), plan["speakers"])
    assert len(ok) >= 36 and check_part(ok, part) == [], check_part(ok, part)
    assert check_part(ok[:10], part)[0].endswith("lines")
    d_term = part["facts"]["decisions"][0]["terms"][0]
    assert any("decision term" in b for b in check_part([dict(l, text=re.sub(d_term, "zzz", l["text"], flags=re.I)) for l in ok], part))
    a0 = part["facts"]["actions"][0]
    assert any("action term" in b for b in check_part([dict(l, text=re.sub(a0["terms"][0], "zzz", l["text"], flags=re.I)) for l in ok], part))
    for key, flag in (("topic_terms", "topic term"), ("rejected_terms", "rejected term")):
        rp = next(x for p in plans for x in p["parts"] if p["language"] == "en" and (x["facts"][key] if key == "topic_terms" else x[key]))
        rl = parse_lines(good_lines(next(p for p in plans if rp in p["parts"]), rp), next(p for p in plans if rp in p["parts"])["speakers"])
        kw = (rp["facts"] if key == "topic_terms" else rp)[key][0]
        assert check_part(rl, rp) == [], check_part(rl, rp)
        assert any(flag in b for b in check_part([dict(l, text=re.sub(kw, "zzz", l["text"], flags=re.I)) for l in rl], rp)), flag
    assert any("silent" in b for b in check_part([l for l in ok if l["speaker"] != plan["speakers"][1]], part))
    unnamed = [dict(l, text=re.sub(a0["owner"], "you", l["text"], flags=re.I)) if l["speaker"] != a0["owner"] else dict(l, text="ok") for l in ok]
    assert any("owner" in b for b in check_part(unnamed, part)), check_part(unnamed, part)
    assert any("Devanagari" in b for b in check_part(ok[:-1] + [dict(ok[-1], text="\u0920\u0940\u0915")], part))
    assert any("Devanagari" in b for b in check_part(ok, dict(part, language="hi")))
    # parse_lines: preamble, unknown speaker, bold names, dashes
    sp = plan["speakers"]
    got = parse_lines(f"Sure, here it is:\n[01:02] **{sp[0]}**: hi\u2014there\n{sp[1].upper()}: yo\n[00:05] Nobody: no\n", sp)
    assert got == [{"speaker": sp[0], "text": "hi,there"}, {"speaker": sp[1], "text": "yo"}], got
    # realize: regenerate twice then pass; always bad drops the meeting; hi plan needs Devanagari
    for lang in ("en", "hinglish", "hi"):
        pl = next(p for p in plans if p["language"] == lang and len(p["parts"]) >= 2)
        calls = []
        def ask(pr):  # part 1 comes back as junk twice, then good; later parts are good at once
            calls.append(pr)
            k = int(re.search(r"part (\d+) of", pr).group(1)) - 1
            return "junk" if k == 0 and calls.count(pr) < 3 else good_lines(pl, pl["parts"][k], lang)
        m = realize(pl, ask)
        assert m and len(calls) == len(pl["parts"]) + 2, (len(calls), len(pl["parts"]))
        assert len(m["parts"]) == len(pl["parts"]) and m["parts"][-1]["end"] == len(m["lines"])
        assert m["gold"]["notes"] == notes_plans.gold_notes(pl) and m["parts"][0]["gold"] == notes_plans.gold_part_facts(pl["parts"][0])
        ts = [sum(int(x) * k for x, k in zip(l["t"].split(":"), (60, 1))) for l in m["lines"]]
        assert ts == sorted(ts) and len(set(ts)) == len(ts)
        calls2 = []
        assert realize(pl, lambda pr: calls2.append(pr) or "junk") is None and len(calls2) == TRIES
    # prompt carries every fact, rejected option and the continuation rules
    pr = prompt(plan, 0, part)
    assert all(t in pr for d in part["facts"]["decisions"] for t in [d["text"]] + d["terms"]) and all(r in pr for r in part["rejected"]) \
        and all(t in pr for t in part["facts"]["topic_terms"] + part["rejected_terms"])
    assert "no greeting" not in pr and ("do not wrap up" in pr) == (len(plan["parts"]) > 1)
    print("notes_realize selftest ok")

if __name__ == "__main__":
    if "--selftest" in sys.argv: selftest()
    else: main()
