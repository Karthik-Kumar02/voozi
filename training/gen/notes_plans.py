#!/usr/bin/env python3
"""Meeting plans and their gold notes. Everything is invented (names, topics, items); nothing from users.
make_plan(rng, topics) -> plan, gold_part_facts(part) -> str (PART_PROMPT layout), gold_notes(plan) -> str (NOTES_PROMPT layout).
`python3 -I training/gen/notes_plans.py --selftest`"""
import random, re, sys

NAMES = ["Aarav", "Meera", "Kabir", "Ishita", "Dev", "Naina", "Vihaan", "Tara", "Arjun", "Sana", "Rhea", "Karan",
         "Anika", "Zoya", "Ravi", "Leela", "Neel", "Ira", "Omar", "Pooja", "Samir", "Diya", "Yash", "Mira",
         "Tomas", "Elena", "Jonas", "Priyal", "Farah", "Hugo", "Lina", "Nikhil", "Esha", "Dario", "Anaya"]
# every object has its own last word, which doubles as a matching term
OBJECTS = ["pricing page", "onboarding flow", "vendor contract", "hiring plan", "demo script", "invoice template",
           "analytics dashboard", "refund policy", "login screen", "release notes", "support queue", "mobile app",
           "design system", "payment gateway", "office lease", "training deck", "newsletter draft", "audit report",
           "cloud bill", "feature roadmap", "customer survey", "test suite", "warehouse layout", "brand guidelines",
           "data export", "sales forecast", "partner agreement", "launch event", "email campaign", "search index",
           "billing module", "intern program", "shipping rates", "help center", "pilot rollout", "api docs",
           "staging server", "site banner", "loyalty scheme", "inventory sheet", "kiosk software", "referral offer",
           "survey results", "security checklist", "price list", "dealer portal", "store layout", "festival promo"]
# phrase: one keyword the transcript must say
TOPIC_POOL = {
    "team morale": "morale",
    "holiday coverage": "holiday",
    "last month's numbers": "month",
    "tool licenses": "licenses",
    "customer complaints": "complaints",
    "the new office seating": "seating",
    "onboarding feedback": "feedback",
    "weekend support rota": "rota",
    "vendor delays": "delays",
    "training needs": "training",
    "overtime rules": "overtime",
    "the demo schedule": "demo",
    "competitor pricing": "competitor",
    "a pending audit": "pending",
    "lunch and learn ideas": "lunch",
    "the quarterly targets": "targets",
    "a recurring outage": "outage",
    "travel approvals": "travel",
    "hiring pipeline": "pipeline",
    "meeting etiquette": "etiquette",
    "documentation gaps": "gaps",
    "the festival season rush": "rush",
    "a delayed shipment": "shipment",
    "testing coverage": "coverage",
    "cost cutting ideas": "cutting",
    "client demos next month": "client",
    "the intern projects": "intern",
    "the monthly newsletter": "newsletter",
    "the dealer visit": "visit",
    "data backups": "backups",
    "stock levels": "stock",
    "the website redesign": "redesign",
    "refund requests": "requests",
    "the retrospective": "retrospective",
    "review turnaround times": "turnaround",
    "parking and commute": "commute",
    "the annual offsite": "offsite",
    "billing disputes": "disputes",
    "a trial customer": "trial",
    "mobile crash reports": "crash",
}
DEC_VERBS = ["Ship", "Delay", "Approve", "Cancel", "Adopt", "Drop", "Move", "Freeze", "Renew", "Merge", "Launch", "Pause"]
ACT_VERBS = ["update", "draft", "review", "send", "test", "schedule", "book", "collect", "share", "prepare", "fix", "publish"]
WHENS = [("on Friday", "friday"), ("next Monday", "monday"), ("by Wednesday", "wednesday"), ("in March", "march"),
         ("after the audit", "audit"), ("next quarter", "quarter")]
NUMBERS = [30, 45, 120, 450, 1200, 2500, 4500, 5000, 7500, 12000, 18000, 36000]
SUFFIX = ["sync", "review", "planning", "kickoff", "standup", "retro"]
LANGS = [("en", 45), ("hinglish", 35), ("hi", 20)]
PARTS_W = [15, 20, 25, 20, 12, 8]  # weights for 1 to 6 parts

def _low(s): return s[0].lower() + s[1:]

def _decision(rng, obj):
    """-> (decision, rejected option text, keyword of the rejected option)"""
    last = obj.split()[-1]
    if rng.random() < 0.3:
        n, m = rng.sample(NUMBERS, 2)
        return ({"text": f"Cap the {obj} budget at {n}", "terms": ["cap", last, str(n)]}, f"cap the {obj} budget at {m}", str(m))
    verb, alt = rng.sample(DEC_VERBS, 2)
    (w, wk), (w2, _) = rng.sample(WHENS, 2)
    return ({"text": f"{verb} the {obj} {w}", "terms": [verb.lower(), last, wk]}, f"{alt.lower()} the {obj} {w2}", alt.lower())

def _action(rng, obj, speakers):
    verb = rng.choice(ACT_VERBS)
    task = f"{verb} the {obj}" + (f" {rng.choice(WHENS)[0]}" if rng.random() < 0.4 else "")
    return {"owner": rng.choice(speakers), "task": task, "terms": [verb, obj.split()[-1]]}

def make_plan(rng, topics):
    lang = rng.choices([l for l, _ in LANGS], [w for _, w in LANGS])[0]
    speakers = rng.sample(NAMES, rng.randint(2, 5))
    n_parts = rng.choices(range(1, 7), PARTS_W)[0]
    no_dec, no_act = rng.random() < 0.20, rng.random() < 0.15
    objs, tops = rng.sample(OBJECTS, 26), rng.sample(list(TOPIC_POOL), 18)
    title = f"{objs.pop().capitalize()} {rng.choice(SUFFIX)}"
    counts = lambda off: [0 if off else rng.choice([0, 1, 1, 2]) for _ in range(n_parts)]
    n_dec, n_act = counts(no_dec), counts(no_act)
    for c, off in ((n_dec, no_dec), (n_act, no_act)):
        if not off and not any(c): c[rng.randrange(n_parts)] = 1  # flag off means at least one item in the meeting
    parts = []
    for i in range(n_parts):
        t = [tops.pop() for _ in range(3 if n_parts == 1 else rng.randint(2, 3))]
        decs, rej, rej_t, acts = [], [], [], []
        for _ in range(n_dec[i]):
            d, r, rt = _decision(rng, objs.pop())
            decs.append(d)
            if rng.random() < 0.6: rej.append(r); rej_t.append(rt)
        for _ in range(n_act[i]):
            acts.append(_action(rng, objs.pop(), speakers))
        if no_dec and rng.random() < 0.5:  # an idea floated and dropped, no decision made
            _, r, rt = _decision(rng, objs.pop())
            rej.append(r); rej_t.append(rt)
        parts.append({"facts": {"topics": t, "topic_terms": [TOPIC_POOL[x] for x in t], "decisions": decs, "actions": acts},
                      "rejected": rej, "rejected_terms": rej_t,
                      "speakers": speakers, "language": lang})  # copied in so check_part needs only the part
    nums = sorted({int(n) for p in parts for x in p["facts"]["decisions"] + p["rejected"]
                   for n in re.findall(r"\d+", x["text"] if isinstance(x, dict) else x)})
    return {"id": "mtg-%06d" % rng.randrange(10**6), "title": title, "language": lang, "speakers": speakers,
            "subject": rng.choice(topics), "parts": parts, "numbers": nums}

def _bullets(items): return "\n".join(f"- {x}" for x in items) if items else "- None"

def _facts(f):
    return (f["topics"], [d["text"] for d in f["decisions"]], [f"{a['owner']}: {a['task']}" for a in f["actions"]])

def gold_part_facts(part):
    t, d, a = _facts(part["facts"])
    return f"Topics:\n{_bullets(t)}\nDecisions:\n{_bullets(d)}\nAction items:\n{_bullets(a)}"

def gold_notes(plan):
    fs = [_facts(p["facts"]) for p in plan["parts"]]
    t, d, a = ([x for f in fs for x in f[i]] for i in range(3))
    k = min(len(d), 2)  # up to 2 decisions, the rest topics; at least 3 topics exist per plan
    summary = [f"Discussed {x}." for x in t[:5 - k]] + [f"Decided to {_low(x)}." for x in d[:k]]
    return f"Title: {plan['title']}\nSummary:\n{_bullets(summary)}\nDecisions:\n{_bullets(d)}\nAction items:\n{_bullets(a)}"

def selftest():
    import os
    sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "eval"))
    from notes import parse_notes
    topics = ["a bug in the checkout page", "a sprint planning discussion"]
    rng, plans = random.Random(5), []
    for _ in range(200):
        p = make_plan(rng, topics); plans.append(p)
        assert 2 <= len(p["speakers"]) <= 5 and len(set(p["speakers"])) == len(p["speakers"]) and 1 <= len(p["parts"]) <= 6
        for part in p["parts"]:
            f = part["facts"]
            assert all(a["owner"] in p["speakers"] for a in f["actions"])
            assert all(t in d["text"].lower() for d in f["decisions"] for t in d["terms"])
            assert all(a["owner"] != "" and all(t in a["task"].lower() for t in a["terms"]) for a in f["actions"])
            assert [TOPIC_POOL[t] for t in f["topics"]] == f["topic_terms"] and all(k in t for t, k in zip(f["topics"], f["topic_terms"]))
            assert len(part["rejected"]) == len(part["rejected_terms"]) and all(k in r.lower() for r, k in zip(part["rejected"], part["rejected_terms"]))
        g = gold_notes(p)
        assert not re.search("[\u2014\u2013]", g)
        n = parse_notes(g)
        assert 3 <= len(n["summary"]) <= 5, g
        assert 2 <= len(n["title"].split()) <= 6 and n["title"] == p["title"], g
        assert len(n["decisions"]) == sum(len(x["facts"]["decisions"]) for x in p["parts"])
        assert len(n["actions"]) == sum(len(x["facts"]["actions"]) for x in p["parts"])
    empty = {"facts": {"topics": [], "decisions": [], "actions": []}, "rejected": []}
    assert gold_part_facts(empty) == "Topics:\n- None\nDecisions:\n- None\nAction items:\n- None"
    big = [make_plan(rng, topics) for _ in range(3000)]  # rates: tolerance 3 points
    pct = lambda f: 100 * sum(map(f, big)) / len(big)
    for lang, want in LANGS:
        assert abs(pct(lambda p: p["language"] == lang) - want) <= 3, lang
    assert abs(pct(lambda p: not any(x["facts"]["decisions"] for x in p["parts"])) - 20) <= 3
    assert abs(pct(lambda p: not any(x["facts"]["actions"] for x in p["parts"])) - 15) <= 3
    assert make_plan(random.Random(9), topics) == make_plan(random.Random(9), topics)
    print("notes_plans selftest ok")

if __name__ == "__main__":
    if "--selftest" in sys.argv: selftest()
