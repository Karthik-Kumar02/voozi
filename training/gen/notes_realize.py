#!/usr/bin/env python3
"""Realize meeting plans as transcripts, written by the local teacher (gemma4:12b only).
python3 -I training/gen/notes_realize.py --n 400 --seed 11 --out training/data/meetings.jsonl
python3 -I training/gen/notes_realize.py --selftest     (fake teacher, no Ollama)
Each line: {id, language, title, speakers, lines: [{t, speaker, text}], parts: [{start, end, gold}], summary_source, gold: {decisions, actions, notes}}.
parts[i] slices lines[start:end]; parts[i].gold is the PART_PROMPT layout, gold.notes the NOTES_PROMPT layout."""
import argparse, json, os, random, re, sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)  # -I drops the script dir from sys.path
sys.path.insert(0, os.path.join(HERE, "..", "eval"))
import teacher, notes_plans
from notes_score import HINDI

TRIES = 3
MIN_LINES, MAX_LINES = 30, 120
MAX_TOKENS = (3000, 7000)  # teacher output cap for Roman and Devanagari parts (the 12b model overshoots the line count)
DEVA = re.compile("[\u0900-\u097F]")
DASH = re.compile("[\u2014\u2013]")
DECIDED = re.compile(r"\b(decided|agreed|approved|resolved|settled|concluded)\b|\bdecisions?\b", re.I)
LANG_TEXT = {
    "en": "English, as people speak at an Indian office.",
    "hinglish": "Roman Hinglish: Hindi written in Roman letters mixed with English, natural chat spelling "
                '("nahi", "kal tak", "theek hai"). No Devanagari script at all.',
    "hi": "Hindi in Devanagari script. Keep the speaker names and the English key words listed below in Latin letters, "
          "exactly as spelled. Every line is mostly Devanagari.",
}

REALISM = ("Make it sound like real colleagues, not a polite script: people interrupt each other and say sorry go on, trail off, "
           "make side comments and jokes, drift off topic for a line or two, ask wait what. Line lengths are uneven: many lines are "
           "only a few words, and some turns run long (three or four sentences). Decisions come out of the talk, not as announcements. ")

def prompt(plan, i, part):
    n, f = len(plan["parts"]), part["facts"]
    p = (f"Write part {i + 1} of {n} of a transcript of a team meeting titled \"{plan['title']}\".\n"
         f"Language: {LANG_TEXT[plan['language']]}\n"
         f"Speakers (everyone speaks several times): {', '.join(plan['speakers'])}.\n"
         f"Write {MIN_LINES} to {MAX_LINES - 70} lines, then stop. One per line, exactly like: [MM:SS] Name: what they say\n"
         + REALISM + "Spoken style, not minutes.\n"
         "Everything below must still be spoken clearly enough that a note taker could write it down.\n")
    if f["topics"]:
        p += (f"Discuss these topics: {'; '.join(f['topics'])}. "
              f"Say these words exactly: {', '.join(f['topic_terms'])}.\n")
    for d in f["decisions"]:
        p += f"The group clearly agrees and decides: {d['text']}. Say these words exactly: {', '.join(d['terms'])}.\n"
    for a in f["actions"]:
        p += (f"{a['owner']} is clearly given the task, or takes it on, by name: {a['task']}. "
              f"Say these words exactly: {', '.join(a['terms'])}.\n")
    for r, k in zip(part["rejected"], part["rejected_terms"]):
        p += (f"Someone proposes this and the group rejects it, so it is NOT a decision: {r}. Say this word exactly: {k}. "
              "Later in this part it comes up again and is dropped again.\n")
    figs = [int(x) for d in f["decisions"] for x in re.findall(r"\d+", d["text"])]
    wrong = [x for x in part["numbers"] if figs and x != figs[0]]
    if figs and wrong:
        p += f"Someone first misremembers the figure {figs[0]} as {wrong[0]}, then another person corrects them to {figs[0]}.\n"
    p += (f"Digits: only {', '.join(map(str, part['numbers']))} may appear as digits, written without commas. "
          "Write every other number in words. Do not add any other decision or task beyond those listed.\n"
          if part["numbers"] else "Write every number in words, no digits. Do not add any other decision or task beyond those listed.\n")
    p += "Do not write a title, a summary or notes. " + ("This continues a meeting already in progress, so no greeting. " if i else "") \
         + ("The meeting goes on after this part, so do not wrap up or say goodbye. " if i < n - 1 else "")
    return p + "Output only the transcript lines."

_LINE = re.compile(r"^\W*(?:\[?\d{1,3}(?::\d{2}){1,2}\]?\s*)?\**([^\W\d][^:\n]{0,30}?)\**\s*:\s*(.+)$")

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

_ONES = "zero one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen".split()
_TENS = "_ _ twenty thirty forty fifty sixty seventy eighty ninety".split()

def num_words(n):
    if n < 20: return _ONES[n]
    if n < 100: return _TENS[n // 10] + ("-" + _ONES[n % 10] if n % 10 else "")
    if n < 1000: return _ONES[n // 100] + " hundred" + (" " + num_words(n % 100) if n % 100 else "")
    return num_words(n // 1000) + " thousand" + (" " + num_words(n % 1000) if n % 1000 else "")

def wordify(text, allowed):
    """Digits the plan does not own become words (the 12b model likes "5 minutes"); decimals and clock times are left for check_part."""
    def sub(m):
        n = int(m.group().replace(",", ""))
        return m.group() if n in allowed else num_words(n)
    return re.sub(r"(?<![\d.:])\d{1,3}(?:,\d{3})+(?![\d]|[.:]\d)|(?<![\d.:,])\d+(?![\d,]|[.:]\d)", sub, text)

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
    if "numbers" in part_plan:
        seen = {int(x) for x in re.findall(r"\d+", re.sub(r"(?<=\d),(?=\d)", "", blob))}
        bad += [f"invented number {x}" for x in sorted(seen - set(part_plan["numbers"]))]
    deva = sum(bool(DEVA.search(t)) for t in texts)
    if part_plan["language"] == "hi":
        if deva < 0.6 * len(texts): bad.append("not Devanagari")
    elif deva: bad.append("Devanagari in a Roman language")
    return bad

SUMMARY_PROMPT = ("Write the summary lines of the notes of a team meeting titled \"{title}\".\n"
    "Topics discussed: {topics}.\nDecisions made: {decisions}.\n"
    "Write 3 to 5 short lines, one per line, plain English: no bullets, no numbering, no headings, no names of people. "
    "Each line is one plain sentence about the topics or the decisions above, in your own words (a decision is stated as made). "
    "{numbers}Do not add any topic, decision or task that is not listed. {nodec}Output only the lines.")

def summary_prompt(plan):
    decs = [d["text"] for p in plan["parts"] for d in p["facts"]["decisions"]]
    nums = sorted({int(x) for d in decs for x in re.findall(r"\d+", d)})
    return SUMMARY_PROMPT.format(
        title=plan["title"], topics="; ".join(t for p in plan["parts"] for t in p["facts"]["topics"]),
        decisions="; ".join(decs) or "none",
        numbers=f"The only numbers you may use are: {', '.join(map(str, nums))}. " if nums else "Do not use any numbers. ",
        nodec="" if decs else "Nothing was decided or agreed, so do not say that anything was. ")

def parse_summary(reply):
    out = [re.sub(r"^\s*(?:[-*\u2022]|\d+[.)])\s*", "", l).strip() for l in reply.splitlines()]
    return [l for l in out if l and not l.endswith(":")]

def check_summary(lines, plan):
    """-> list of problems for teacher-written summary lines; empty means usable."""
    bad, text = [], "\n".join(lines)
    decs = [d for p in plan["parts"] for d in p["facts"]["decisions"]]
    if not 3 <= len(lines) <= 5: bad.append(f"{len(lines)} lines")
    allowed = {x for d in decs for x in re.findall(r"\d+", d["text"])}
    bad += [f"number {x}" for x in sorted(set(re.findall(r"\d+", text)) - allowed)]
    if DEVA.search(text) or any(w in HINDI for w in re.findall(r"\w+", text.lower())): bad.append("not English")
    if DASH.search(text) or " - " in text or "--" in text: bad.append("dash")
    bad += [f"name {n}" for n in notes_plans.NAMES if n not in plan["speakers"] and re.search(rf"\b{n}\b", text)]
    # a line must be about the plan: a topic word, a topic keyword or a decision term
    words = {w for p in plan["parts"] for t in p["facts"]["topics"] for w in re.findall(r"[a-z]{5,}", t.lower())}
    words |= {k.lower() for p in plan["parts"] for k in p["facts"]["topic_terms"]} | {t for d in decs for t in d["terms"]}
    for l in lines:
        if len(l.split()) > 30: bad.append("long line")
        if not any(w in l.lower() for w in words): bad.append(f"off topic: {l[:30]}")
        if DECIDED.search(l):  # a decision claim must carry the terms of a real decision
            if not any(sum(t in l.lower() for t in d["terms"]) >= min(2, len(d["terms"])) for d in decs):
                bad.append(f"invented decision: {l[:30]}")
    return bad

def write_summary(plan, ask, log=lambda *a: None):
    """-> (lines, source). The teacher gets TRIES tries; then the deterministic template summary."""
    for attempt in range(TRIES):
        lines = parse_summary(ask(summary_prompt(plan), 0.5))
        bad = check_summary(lines, plan)
        if not bad: return lines, "teacher"
        log(f"{plan['id']} summary try {attempt + 1}: {bad[:3]}")
    return notes_plans.template_summary(plan), "template"

def realize(plan, ask=None, log=lambda *a: None):
    """-> meeting record, or None when a part fails TRIES times. ask(prompt, temperature) -> str."""
    ask = ask or (lambda p, t=0.9, n=None: teacher.ask(p, temperature=t, json_mode=False, max_tokens=n))
    lines, parts, clock = [], [], 0
    rng = random.Random(plan["id"])
    for i, part in enumerate(plan["parts"]):
        for attempt in range(TRIES):
            reply = ask(prompt(plan, i, part), 0.9, MAX_TOKENS[plan["language"] == "hi"])
            got = parse_lines(reply, plan["speakers"])
            got = [dict(l, text=wordify(l["text"], part["numbers"])) for l in got[:MAX_LINES]]  # an over-long part keeps its first lines; check_part still wants every fact in them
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
    summary, source = write_summary(plan, ask, log)
    return {"id": plan["id"], "language": plan["language"], "title": plan["title"], "speakers": plan["speakers"],
            "lines": lines, "parts": parts, "summary_source": source,
            "gold": {"decisions": [d for p in plan["parts"] for d in p["facts"]["decisions"]],
                     "actions": [a for p in plan["parts"] for a in p["facts"]["actions"]],
                     "notes": notes_plans.gold_notes(plan, summary)}}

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
    def good_lines(plan, part, lang=None, digits=False):
        f, ls = part["facts"], []
        for k in range(36):
            ls.append(f"{plan['speakers'][k % len(plan['speakers'])]}: okay point {chr(97 + k % 26)}")
        ls.append(f"{plan['speakers'][0]}: we also talked about " + " and ".join(f["topic_terms"]))
        for r in part["rejected_terms"]: ls.append(f"{plan['speakers'][0]}: someone said {r} but no")
        for d in f["decisions"]: ls.append(f"{plan['speakers'][0]}: we agreed, {d['text']}")
        for x in f["actions"]: ls.append(f"{plan['speakers'][0]}: {x['owner']}, please {x['task']}")
        if digits: ls.append(f"{plan['speakers'][1]}: give me 5 minutes")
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
    assert parse_lines(f"[00:12:05] {sp[0]}: long clock", sp) == [{"speaker": sp[0], "text": "long clock"}]
    assert got == [{"speaker": sp[0], "text": "hi,there"}, {"speaker": sp[1], "text": "yo"}], got
    assert wordify("in 5 minutes, 20 people, 1,250 rupees, 100 percent, 12000 ok, 5.5 and 10:30", [12000]) == \
        "in five minutes, twenty people, one thousand two hundred fifty rupees, one hundred percent, 12000 ok, 5.5 and 10:30"
    assert num_words(0) == "zero" and num_words(45) == "forty-five" and num_words(7500) == "seven thousand five hundred"
    # invented numbers (here a decimal, which wordify leaves alone) are flagged, plan numbers are fine
    assert any("invented number 777" in b for b in check_part(ok[:-1] + [dict(ok[-1], text="we need 777.5 more")], part))
    assert any("invented number 5000" in b for b in check_part(ok[:-1] + [dict(ok[-1], text="about 5,000 maybe")], dict(part, numbers=[12])))
    # check_summary: a good template summary passes, every bad kind is flagged
    for pl in plans:
        good = notes_plans.template_summary(pl)
        assert check_summary(good, pl) == [], (check_summary(good, pl), good)
    spk = lambda pl: [n for n in notes_plans.NAMES if n not in pl["speakers"]][0]
    nodec = next(p for p in plans if not any(x["facts"]["decisions"] for x in p["parts"]))
    withdec = next(p for p in plans if any(x["facts"]["decisions"] for x in p["parts"]))
    g = notes_plans.template_summary(withdec)
    topic = withdec["parts"][0]["facts"]["topics"][0]
    for name, lines, pl in [("lines", g[:2], withdec), ("lines", g + g, withdec), ("number", g[:2] + ["Discussed " + topic + " with a budget of 999."], withdec),
                            ("not English", g[:2] + [f"Discussed {topic} \u0920\u0940\u0915 \u0939\u0948."], withdec),
                            ("dash", g[:2] + [f"Discussed {topic} \u2014 briefly."], withdec),
                            ("name", g[:2] + [f"{spk(withdec)} discussed {topic}."], withdec),
                            ("off topic", g[:2] + ["The weather was nice today."], withdec),
                            ("invented decision", g[:2] + [f"The team agreed to hire ten people about {topic}."], withdec),
                            ("invented decision", notes_plans.template_summary(nodec)[:2] + [f"Everyone agreed on {nodec['parts'][0]['facts']['topics'][0]}."], nodec)]:
        assert any(name in b for b in check_summary(lines, pl)), (name, check_summary(lines, pl))
    assert parse_summary("Summary:\n- one\n* two\n3. three\n\n") == ["one", "two", "three"]
    # realize: regenerate twice then pass; always bad drops the meeting; hi plan needs Devanagari; summary from the teacher
    for lang in ("en", "hinglish", "hi"):
        pl = next(p for p in plans if p["language"] == lang and len(p["parts"]) >= 2)
        calls, sums = [], []
        tsum = notes_plans.template_summary(pl)[::-1]  # same lines, other order: distinguishable from the template
        def ask(pr, t=0.9, n=None):  # part 1 comes back as junk twice, then good; later parts are good at once
            calls.append(pr)
            if pr.startswith("Write the summary"): sums.append(pr); return "\n".join(f"- {l}" for l in tsum)
            k = int(re.search(r"part (\d+) of", pr).group(1)) - 1
            return "junk" if k == 0 and calls.count(pr) < 3 else good_lines(pl, pl["parts"][k], lang, True)
        m = realize(pl, ask)
        assert m and len(calls) == len(pl["parts"]) + 3, (len(calls), len(pl["parts"]))
        assert any("give me five minutes" in l["text"] for l in m["lines"]) and not any("5 minutes" in l["text"] for l in m["lines"])
        assert m["summary_source"] == "teacher" and m["gold"]["notes"] == notes_plans.gold_notes(pl, tsum)
        assert len(m["parts"]) == len(pl["parts"]) and m["parts"][-1]["end"] == len(m["lines"])
        assert m["parts"][0]["gold"] == notes_plans.gold_part_facts(pl["parts"][0])  # part facts stay deterministic
        ts = [sum(int(x) * k for x, k in zip(l["t"].split(":"), (60, 1))) for l in m["lines"]]
        assert ts == sorted(ts) and len(set(ts)) == len(ts)
        calls2 = []
        assert realize(pl, lambda pr, t=0.9, n=None: calls2.append(pr) or "junk") is None and len(calls2) == TRIES
        # three bad summaries: fall back to the template, gold notes equal the deterministic ones
        calls3 = []
        def ask3(pr, t=0.9, n=None):
            calls3.append(pr)
            return "Nothing here." if pr.startswith("Write the summary") else good_lines(pl, pl["parts"][int(re.search(r"part (\d+) of", pr).group(1)) - 1], lang)
        m3 = realize(pl, ask3)
        assert m3["summary_source"] == "template" and m3["gold"]["notes"] == notes_plans.gold_notes(pl)
        assert sum(c.startswith("Write the summary") for c in calls3) == TRIES
    # prompt carries every fact, rejected option and the continuation rules
    pr = prompt(plan, 0, part)
    assert all(t in pr for d in part["facts"]["decisions"] for t in [d["text"]] + d["terms"]) and all(r in pr for r in part["rejected"]) \
        and all(t in pr for t in part["facts"]["topic_terms"] + part["rejected_terms"])
    assert "interrupt" in pr and "uneven" in pr and "titled" in pr and plan["title"] in pr and "loosely" not in pr
    assert ("comes up again and is dropped again" in pr) == bool(part["rejected"])
    numpart = next(x for p in plans for x in p["parts"] if len(p["numbers"]) >= 2 and any(re.search(r"\d", d["text"]) for d in x["facts"]["decisions"]))
    pn = prompt(next(p for p in plans if numpart in p["parts"]), 0, numpart)
    assert "misremembers" in pn and "corrects" in pn and "Digits: only" in pn
    assert "no digits" in prompt(nodec, 0, nodec["parts"][0]) or nodec["numbers"]
    sp_ = summary_prompt(nodec)
    assert "Decisions made: none" in sp_ and "do not say that anything was" in sp_ and "3 to 5" in sp_
    assert "no greeting" not in pr and ("do not wrap up" in pr) == (len(plan["parts"]) > 1)
    print("notes_realize selftest ok")

if __name__ == "__main__":
    if "--selftest" in sys.argv: selftest()
    else: main()
