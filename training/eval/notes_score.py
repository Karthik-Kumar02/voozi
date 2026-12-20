#!/usr/bin/env python3
"""Scorer for meeting notes (spec section 4). usage: notes_score.py --selftest
score_meeting(notes, meeting) -> dict; notes is parse_notes' dict or None when the reply did not parse."""
import re, sys

DEV = re.compile(r"[ऀ-ॿ]")
HINDI = {"hai", "nahi", "ki", "ka", "ke", "ko", "mein", "aur", "kya", "toh", "bhi", "tha"}

def _lines(notes):
    return notes["summary"] + notes["decisions"] + notes["actions"] + [notes["title"]]

def _english(notes):
    text = "\n".join(_lines(notes))
    words = re.findall(r"\w+", text.lower())
    hi = sum(w in HINDI for w in words)
    return not DEV.search(text) and hi / max(1, len(words)) < 0.02

def _names(meeting):
    return {(s["name"] if isinstance(s, dict) else s).strip().lower() for s in meeting["speakers"]}

def score_meeting(notes, meeting):
    gold = meeting["gold"]
    gd, ga = gold["decisions"], gold["actions"]
    r = {"parsed": notes is not None, "english": False, "decision_hit": 0, "decision_n": len(gd),
         "action_hit": 0, "action_n": len(ga), "invented_owners": 0, "invented_numbers": 0,
         "title_ok": False, "summary_ok": False}
    if notes is None:
        r["decision_recall"] = r["action_recall"] = 0.0
        return r
    low = lambda ls: [l.lower() for l in ls]
    dec, act = low(notes["decisions"]), low(notes["actions"])
    r["decision_hit"] = sum(any(all(t.lower() in l for t in g["terms"]) for l in dec) for g in gd)
    r["action_hit"] = sum(any(g["owner"].lower() in l and all(t.lower() in l for t in g["terms"]) for l in act) for g in ga)
    r["decision_recall"] = r["decision_hit"] / len(gd) if gd else 1.0
    r["action_recall"] = r["action_hit"] / len(ga) if ga else 1.0
    names = _names(meeting)
    r["invented_owners"] = sum(a.split(":", 1)[0].strip().lower() not in names if ":" in a else True for a in notes["actions"])
    seen = set(re.findall(r"\d+", " ".join(l["text"] for l in meeting["lines"])))
    r["invented_numbers"] = len(set(re.findall(r"\d+", "\n".join(_lines(notes)))) - seen)
    r["english"] = _english(notes)
    r["title_ok"] = 2 <= len(notes["title"].split()) <= 6
    r["summary_ok"] = 3 <= len(notes["summary"]) <= 5
    return r

def summarize(scores):
    n = len(scores)
    ratio = lambda a, b: sum(s[a] for s in scores) / sum(s[b] for s in scores) if sum(s[b] for s in scores) else 1.0
    cnt = lambda k: sum(1 for s in scores if s[k])
    tot = lambda k: sum(s[k] for s in scores)
    # recall is pooled over all gold items (micro), so meetings with more facts weigh more
    return {"n": n, "parsed": cnt("parsed"), "english": cnt("english"), "title_ok": cnt("title_ok"),
            "summary_ok": cnt("summary_ok"), "decision_recall": ratio("decision_hit", "decision_n"),
            "action_recall": ratio("action_hit", "action_n"), "invented_owners": tot("invented_owners"),
            "invented_numbers": tot("invented_numbers")}

def selftest():
    M = {"id": "t1", "speakers": ["Priya", "Rohan"],
         "lines": [{"t": "00:05", "speaker": "Priya", "text": "We ship the beta on Friday, no wait, the launch stays."},
                   {"t": "00:20", "speaker": "Rohan", "text": "I will update the pricing page. Budget is 5000."}],
         "gold": {"decisions": [{"terms": ["ship", "beta", "friday"]}],
                  "actions": [{"owner": "Rohan", "terms": ["pricing", "page"]}], "numbers": ["5000"], "rejected": ["x"]}}
    good = {"title": "Beta launch sync", "summary": ["Beta ships.", "Pricing page update.", "Budget agreed."],
            "decisions": ["Ship the beta on Friday"], "actions": ["Rohan: update the pricing page"]}
    s = score_meeting(good, M)
    assert s["parsed"] and s["english"] and s["title_ok"] and s["summary_ok"], s
    assert s["decision_recall"] == 1.0 and s["action_recall"] == 1.0, s
    assert s["invented_owners"] == 0 and s["invented_numbers"] == 0, s
    z = dict(good, actions=["Zoya: update the pricing page"])
    s = score_meeting(z, M); assert s["invented_owners"] == 1 and s["action_recall"] == 0.0, s
    n = dict(good, summary=good["summary"][:2] + ["Launch moves to the 14th."])
    assert score_meeting(n, M)["invented_numbers"] == 1
    none = dict(good, decisions=[], actions=[])
    M0 = dict(M, gold={"decisions": [], "actions": [], "numbers": []})
    s = score_meeting(none, M0); assert s["decision_recall"] == 1.0 and s["action_recall"] == 1.0, s
    dv = dict(good, summary=["Beta ships.", "बीटा शुक्रवार को।", "Budget agreed."])
    assert score_meeting(dv, M)["english"] is False
    hi = dict(good, summary=["kal ka plan hai", "yeh nahi hoga aur toh bhi", "Budget agreed."])
    assert score_meeting(hi, M)["english"] is False
    assert score_meeting(dict(good, title="Beta"), M)["title_ok"] is False
    assert score_meeting(dict(good, summary=["a"]), M)["summary_ok"] is False
    s = score_meeting(None, M); assert not s["parsed"] and s["decision_recall"] == 0.0, s
    t = summarize([score_meeting(good, M), score_meeting(z, M), score_meeting(None, M)])
    assert t["n"] == 3 and t["parsed"] == 2 and t["invented_owners"] == 1, t
    assert abs(t["decision_recall"] - 2 / 3) < 1e-9 and abs(t["action_recall"] - 1 / 3) < 1e-9, t
    print("notes_score selftest ok")

if __name__ == "__main__":
    if "--selftest" in sys.argv: selftest()
    else: sys.exit(__doc__)
