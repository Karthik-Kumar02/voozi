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
           "billing module", "intern program", "shipping rates", "help center", "pilot rollout", "API docs",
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
# {obj} is the object, {last} its last word, {when}/{wk} a deadline and its keyword, {n} a number.
# Every term is lowercase and literally inside the text, so a model's line can be matched on it.
DECISIONS = [
    ("Ship the {obj} by {when}", ["ship", "{last}", "{wk}"]),
    ("Postpone the {obj} to {when}", ["postpone", "{last}", "{wk}"]),
    ("Move the {obj} review to {when}", ["move", "{last}", "{wk}"]),
    ("Freeze the {obj} until {when}", ["freeze", "{last}", "{wk}"]),
    ("Switch the {obj} to weekly updates", ["switch", "{last}", "weekly"]),
    ("Cancel the {obj} for now", ["cancel", "{last}"]),
    ("Drop the {obj} from the plan", ["drop", "{last}"]),
    ("Approve a budget of {n} for the {obj}", ["approve", "{last}", "{n}"]),
    ("Reduce the {obj} budget to {n}", ["reduce", "{last}", "{n}"]),
    ("Cap the {obj} budget at {n}", ["cap", "{last}", "{n}"]),
    ("Raise the {obj} price to {n}", ["raise", "{last}", "{n}"]),
    ("Hire a contractor for the {obj}", ["hire", "contractor", "{last}"]),
    ("Adopt a weekly check for the {obj}", ["adopt", "weekly", "{last}"]),
    ("Merge the {obj} work into the main release", ["merge", "{last}", "release"]),
    ("Renew the {obj} for another year", ["renew", "{last}", "year"]),
    ("Hand the {obj} over to the support team", ["hand", "{last}", "support"]),
    ("Pause the {obj} until legal replies", ["pause", "{last}", "legal"]),
    ("Go with the cheaper option for the {obj}", ["cheaper", "{last}"]),
]
ACTIONS = [
    ("update the {obj}", ["update", "{last}"]),
    ("send the {obj} to the client", ["send", "{last}", "client"]),
    ("draft a short note on the {obj}", ["draft", "{last}"]),
    ("check the {obj} with finance", ["check", "{last}", "finance"]),
    ("book a call about the {obj}", ["book", "{last}", "call"]),
    ("test the {obj} on a staging copy", ["test", "{last}", "staging"]),
    ("collect feedback on the {obj} from the team", ["collect", "{last}", "feedback"]),
    ("share the {obj} with everyone before {when}", ["share", "{last}", "{wk}"]),
    ("fix the open issues in the {obj}", ["fix", "{last}", "issues"]),
    ("prepare slides for the {obj}", ["prepare", "{last}", "slides"]),
    ("follow up with legal on the {obj}", ["follow", "{last}", "legal"]),
    ("publish the {obj} by {when}", ["publish", "{last}", "{wk}"]),
    ("compare three quotes for the {obj}", ["compare", "{last}", "quotes"]),
    ("schedule a review of the {obj}", ["schedule", "{last}", "review"]),
]
WHENS = [("Friday", "friday"), ("Monday", "monday"), ("Wednesday", "wednesday"), ("Thursday", "thursday"),
         ("March", "march"), ("April", "april"), ("the end of the quarter", "quarter"), ("next sprint", "sprint")]
# one anchor topic per part about its first item: (phrase, keyword the transcript must say)
ANCHORS = [("the {obj} timeline", "timeline"), ("risks with the {obj}", "risks"),
           ("open questions on the {obj}", "questions"), ("feedback so far on the {obj}", "feedback")]
NUMBERS = [30, 45, 120, 450, 1200, 2500, 4500, 5000, 7500, 12000, 18000, 36000]
TITLE_SUFFIX = {"dec": ["decisions", "review", "planning", "sign-off", "update"],
                "act": ["follow-ups", "planning", "check-in", "catch-up"],
                "top": ["discussion", "check-in", "catch-up", "review"]}
LANGS = [("en", 45), ("hinglish", 35), ("hi", 20)]
PARTS_W = [15, 20, 25, 20, 12, 8]  # weights for 1 to 6 parts

def _low(s): return s[0].lower() + s[1:]

def _fill(rng, tpl, obj):
    text, terms = tpl
    when, wk = rng.choice(WHENS)
    f = dict(obj=obj, last=obj.split()[-1], when=when, wk=wk, n=rng.choice(NUMBERS))
    return text.format(**f), [t.format(**f) for t in terms]

def _decision(rng, obj):
    """-> (decision, rejected option text, keyword of the rejected option)"""
    t, alt = rng.sample(DECISIONS, 2)
    text, terms = _fill(rng, t, obj)
    return {"text": text, "terms": terms}, _low(_fill(rng, alt, obj)[0]), alt[1][0]

def _action(rng, obj, speakers):
    task, terms = _fill(rng, rng.choice(ACTIONS), obj)
    if "by " not in task and rng.random() < 0.4: task += f" by {rng.choice(WHENS)[0]}"
    return {"owner": rng.choice(speakers), "task": task, "terms": terms}

def _title(rng, kind, subject):
    if kind == "top": subject = re.sub(r"^(the|a) ", "", subject)
    return f"{subject[0].upper() + subject[1:]} {rng.choice(TITLE_SUFFIX[kind])}"

def make_plan(rng, topics):
    lang = rng.choices([l for l, _ in LANGS], [w for _, w in LANGS])[0]
    speakers = rng.sample(NAMES, rng.randint(2, 5))
    n_parts = rng.choices(range(1, 7), PARTS_W)[0]
    no_dec, no_act = rng.random() < 0.20, rng.random() < 0.15
    objs, tops = rng.sample(OBJECTS, 26), rng.sample(list(TOPIC_POOL), 18)
    counts = lambda off: [0 if off else rng.choice([0, 1, 1, 2]) for _ in range(n_parts)]
    n_dec, n_act = counts(no_dec), counts(no_act)
    for c, off in ((n_dec, no_dec), (n_act, no_act)):
        if not off and not any(c): c[rng.randrange(n_parts)] = 1  # flag off means at least one item in the meeting
    parts, main = [], {}
    for i in range(n_parts):
        decs, rej, rej_t, acts, first = [], [], [], [], None
        for _ in range(n_dec[i]):
            obj = objs.pop(); first = first or obj; main.setdefault("dec", obj)
            d, r, rt = _decision(rng, obj)
            decs.append(d)
            if rng.random() < 0.6: rej.append(r); rej_t.append(rt)
        for _ in range(n_act[i]):
            obj = objs.pop(); first = first or obj; main.setdefault("act", obj)
            acts.append(_action(rng, obj, speakers))
        if no_dec and rng.random() < 0.5:  # an idea floated and dropped, no decision made
            _, r, rt = _decision(rng, objs.pop())
            rej.append(r); rej_t.append(rt)
        t, tt = [], []
        if first:  # the part's first item is also a topic, so topics, facts and title agree
            phrase, kw = rng.choice(ANCHORS)
            t.append(phrase.format(obj=first)); tt.append(kw)
        for _ in range((3 if n_parts == 1 else rng.randint(2, 3)) - len(t)):
            t.append(tops.pop()); tt.append(TOPIC_POOL[t[-1]])
        parts.append({"facts": {"topics": t, "topic_terms": tt, "decisions": decs, "actions": acts},
                      "rejected": rej, "rejected_terms": rej_t,
                      "speakers": speakers, "language": lang})  # copied in so check_part needs only the part
    nums = sorted({int(n) for p in parts for x in p["facts"]["decisions"] + p["rejected"]
                   for n in re.findall(r"\d+", x["text"] if isinstance(x, dict) else x)})
    for p in parts: p["numbers"] = nums
    kind = "dec" if "dec" in main else "act" if "act" in main else "top"
    title = _title(rng, kind, main.get(kind) or parts[0]["facts"]["topics"][0])
    return {"id": "mtg-%06d" % rng.randrange(10**6), "title": title, "language": lang, "speakers": speakers,
            "subject": rng.choice(topics), "parts": parts, "numbers": nums}

def _bullets(items): return "\n".join(f"- {x}" for x in items) if items else "- None"

def _facts(f):
    return (f["topics"], [d["text"] for d in f["decisions"]], [f"{a['owner']}: {a['task']}" for a in f["actions"]])

def gold_part_facts(part):
    t, d, a = _facts(part["facts"])
    return f"Topics:\n{_bullets(t)}\nDecisions:\n{_bullets(d)}\nAction items:\n{_bullets(a)}"

SEEN = ["Discussed {}.", "The team went over {}.", "Talked through {}."]

def template_summary(plan):
    """Deterministic fallback summary: up to 2 decisions, the rest topics (a plan always has at least 3 topics)."""
    t = [x for p in plan["parts"] for x in p["facts"]["topics"]]
    d = [x["text"] for p in plan["parts"] for x in p["facts"]["decisions"]]
    k = min(len(d), 2)
    return [SEEN[i % 3].format(x) for i, x in enumerate(t[:5 - k])] + [f"Decided to {_low(x)}." for x in d[:k]]

def gold_notes(plan, summary=None):
    """summary: 3 to 5 lines (teacher written, validated by notes_realize.check_summary); default is template_summary."""
    d = [x for p in plan["parts"] for x in _facts(p["facts"])[1]]
    a = [x for p in plan["parts"] for x in _facts(p["facts"])[2]]
    return (f"Title: {plan['title']}\nSummary:\n{_bullets(summary or template_summary(plan))}\n"
            f"Decisions:\n{_bullets(d)}\nAction items:\n{_bullets(a)}")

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
            assert len(f["topics"]) == len(f["topic_terms"]) and 2 <= len(f["topics"]) <= 3
            assert all(TOPIC_POOL[t] == k if t in TOPIC_POOL else k in t and k in [a[1] for a in ANCHORS]
                       for t, k in zip(f["topics"], f["topic_terms"]))
            assert part["numbers"] == p["numbers"] and all(int(n) in p["numbers"] for d in f["decisions"] for n in re.findall(r"\d+", d["text"]))
            assert len(part["rejected"]) == len(part["rejected_terms"]) and all(k in r.lower() for r, k in zip(part["rejected"], part["rejected_terms"]))
        heard = " ".join([t for x in p["parts"] for t in x["facts"]["topics"]] + [d["text"] for x in p["parts"] for d in x["facts"]["decisions"]]
                         + [a["task"] for x in p["parts"] for a in x["facts"]["actions"]]).lower()
        assert p["title"].lower().rsplit(" ", 1)[0] in heard, (p["title"], heard)  # the title is about what was discussed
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
    first = lambda items: {t[0] for x in big for p in x["parts"] for it in p["facts"][items] for t in [it["terms"]]}
    assert len(DECISIONS) >= 12 and len(ACTIONS) >= 12 and len(first("decisions")) == len(DECISIONS) and len(first("actions")) == len(ACTIONS)
    assert len({p["title"] for p in big}) > 150
    assert make_plan(random.Random(9), topics) == make_plan(random.Random(9), topics)
    print("notes_plans selftest ok")

if __name__ == "__main__":
    if "--selftest" in sys.argv: selftest()
