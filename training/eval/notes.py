#!/usr/bin/env python3
"""Meeting notes pipeline (same part and merge steps as the app) and its eval CLI.
usage: notes.py --url U --token T --meetings <json> --label L [--model mlx]
       notes.py --selftest"""
import argparse, json, os, re, sys, time, urllib.request
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import notes_score

_P = json.load(open(os.path.join(HERE, "..", "prompts", "notes.json")))
PART_PROMPT, NOTES_PROMPT = _P["part"], _P["notes"]
BUDGET_TOKENS, MERGE_CHARS = 2500, 8000

def _stamp(t):
    if isinstance(t, (int, float)): t = "%02d:%02d" % divmod(int(t), 60)
    return t

def line_text(l): return f"[{_stamp(l['t'])}] {l['speaker']}: {l['text']}"

def transcript_text(lines): return "\n".join(line_text(l) for l in lines)

def split_parts(lines, budget_tokens=BUDGET_TOKENS, count=None):
    """Greedy parts on line boundaries; count(str) -> tokens of a formatted line."""
    parts, cur, used = [], [], 0
    for l in lines:
        n = count(line_text(l))
        if n > budget_tokens:  # over budget alone: its own part
            if cur: parts.append(cur)
            parts.append([l]); cur, used = [], 0
        elif cur and used + n > budget_tokens:
            parts.append(cur); cur, used = [l], n
        else:
            cur.append(l); used += n
    return parts + ([cur] if cur else [])

def _join(replies): return "\n\n".join(f"Part {i}:\n{r}" for i, r in enumerate(replies, 1))

def write_notes(lines, call, count):
    if not lines: raise ValueError("nothing to write notes from")
    parts = split_parts(lines, BUDGET_TOKENS, count)
    if len(parts) == 1: return call(NOTES_PROMPT, transcript_text(lines))
    replies = [call(PART_PROMPT, transcript_text(p)) for p in parts]
    while len(replies) > 1 and len(_join(replies)) > MERGE_CHARS:
        replies = [call(PART_PROMPT, _join(replies[i:i + 2])) if i + 1 < len(replies) else replies[i]
                   for i in range(0, len(replies), 2)]
    return call(NOTES_PROMPT, _join(replies))

_HEAD = {"title": "title", "summary": "summary", "decisions": "decisions", "action items": "actions"}

def parse_notes(reply):
    """Same rules as the app's parse_notes. Raises ValueError when there is no summary item."""
    out, sec = {"title": "", "summary": [], "decisions": [], "actions": []}, None
    for raw in reply.splitlines():
        s = raw.strip()
        if not s: continue
        h = re.sub(r"^[#*\s]+", "", s)
        name, sep, rest = h.partition(":")
        key = _HEAD.get(name.strip(" *").lower())
        if key and (sep or h.strip(" *").lower() in _HEAD):
            sec = key
            rest = rest.strip(" *") if sep else ""
            if key == "title" and rest: out["title"] = rest
            continue
        if sec and s[0] in "-*\u2022":
            item = s[1:].strip()
            if item.rstrip(".").lower() == "none" or not item: continue
            if sec == "title":
                continue
            out[sec].append(item)
    if not out["summary"]: raise ValueError("no summary in reply")
    out["summary"] = out["summary"][:5]
    out["title"] = out["title"] or "Meeting"
    return out

def make_counter():
    """Qwen3 token counter from a locally cached tokenizer (never downloads); else words * 1.6."""
    try:
        os.environ["HF_HUB_OFFLINE"] = "1"
        from transformers import AutoTokenizer
        import glob  # snapshot folder directly: works before refs/main exists
        snap = sorted(glob.glob(os.path.expanduser("~/.cache/huggingface/hub/models--Qwen--Qwen3-1.7B/snapshots/*/tokenizer.json")))[0]
        tok = AutoTokenizer.from_pretrained(os.path.dirname(snap), local_files_only=True)
        return (lambda s: len(tok.encode(s))), "qwen3-tokenizer"
    except Exception:
        return (lambda s: int(len(s.split()) * 1.6) + 1), "fallback words*1.6"

def engine_call(url, token, model):
    def call(system, text):
        body = json.dumps({"model": model, "stream": False, "temperature": 0, "max_tokens": 1024,
                           "chat_template_kwargs": {"enable_thinking": False},
                           "messages": [{"role": "system", "content": system}, {"role": "user", "content": text}]}).encode()
        req = urllib.request.Request(url + "/v1/chat/completions", body,
                                     {"Content-Type": "application/json", "Authorization": f"Bearer {token}"})
        with urllib.request.urlopen(req, timeout=300) as r:
            out = json.loads(r.read())["choices"][0]["message"]["content"] or ""
        out = re.sub(r"<think>.*?</think>", "", out, flags=re.S)
        return re.sub(r"^.*?</think>", "", out, flags=re.S).strip()
    return call

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--url", required=True); ap.add_argument("--token", default="")
    ap.add_argument("--meetings", required=True); ap.add_argument("--label", required=True)
    ap.add_argument("--model", default="mlx")
    a = ap.parse_args()
    count, counter = make_counter()
    print("token counter:", counter)
    call = engine_call(a.url, a.token, a.model)
    call(NOTES_PROMPT, "[00:00] A: Reply with OK.")  # warmup
    meetings = json.load(open(a.meetings)); rows, scores = [], []
    for m in meetings:
        t0 = time.perf_counter(); reply = ""; err = None
        try: reply = write_notes(m["lines"], call, count)
        except Exception as e: err = str(e)
        secs = time.perf_counter() - t0
        try: notes = parse_notes(reply)
        except ValueError: notes = None
        s = notes_score.score_meeting(notes, m); scores.append(s)
        rows.append({"id": m["id"], "seconds": secs, "error": err, "reply": reply, "notes": notes, "score": s})
        print(f"{m['id']}: {secs:.1f}s parsed={s['parsed']} dec={s['decision_recall']:.2f} act={s['action_recall']:.2f} "
              f"owners={s['invented_owners']} numbers={s['invented_numbers']} english={s['english']}")
    summ = notes_score.summarize(scores)
    summ["seconds_per_meeting"] = sum(r["seconds"] for r in rows) / max(1, len(rows))
    print(json.dumps(summ, indent=1))
    d = os.path.join(HERE, "results", a.label); os.makedirs(d, exist_ok=True)
    p = os.path.join(d, os.path.splitext(os.path.basename(a.meetings))[0] + "-notes.json")
    json.dump({"label": a.label, "counter": counter, "summary": summ, "meetings": rows}, open(p, "w"), ensure_ascii=False, indent=1)
    print("wrote", p)

def selftest():
    L = lambda t, s, x: {"t": t, "speaker": s, "text": x}
    lines = [L("00:01", "A", "one two"), L("00:09", "B", "three four five"), L("01:00", "A", "six"),
             L("01:30", "B", "seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen")]
    wc = lambda s: len(s.split())
    assert transcript_text(lines[:2]) == "[00:01] A: one two\n[00:09] B: three four five"
    assert transcript_text([L(75, "A", "x")]) == "[01:15] A: x"
    # formatted lines cost 4, 5, 3 and 13 words: 4+5 fits in 10, +3 does not, 13 is over budget alone
    assert split_parts(lines, 10, wc) == [lines[:2], [lines[2]], [lines[3]]]
    assert split_parts(lines, 100, wc) == [lines] and split_parts([], 10, wc) == []
    seen = []
    def call(system, text):
        seen.append(system); return "Topics:\n- t" if system == PART_PROMPT else "NOTES"
    assert write_notes(lines, call, wc) == "NOTES" and seen == [NOTES_PROMPT]  # small enough: one part
    seen.clear(); big = lambda s: wc(s) * 400  # 2500 budget now splits these lines into 4 parts
    assert write_notes(lines, call, big) == "NOTES"
    assert seen == [PART_PROMPT] * 4 + [NOTES_PROMPT], seen
    calls = []  # long replies: 4 parts of 5000 chars merge pairwise (2 calls), again (1 call), then notes
    def call2(system, text):
        calls.append((system, text)); return "x" * 5000 if system == PART_PROMPT else "N"
    write_notes(lines, call2, big)
    assert [s for s, _ in calls] == [PART_PROMPT] * 7 + [NOTES_PROMPT], [s for s, _ in calls]
    assert calls[4][1].startswith("Part 1:\nxxx") and "Part 2:\n" in calls[4][1]
    assert len(calls[-1][1]) <= MERGE_CHARS and calls[-1][1].startswith("Part 1:\n")
    try: write_notes([], call, wc); assert False
    except ValueError: pass
    R = "Title: Q4 launch sync\n**Summary**\n- Launch moves a week.\n## Decisions:\n- None\nAction items\n* Priya: update the plan\n\u2022 Rohan: send it\n"
    assert parse_notes(R) == {"title": "Q4 launch sync", "summary": ["Launch moves a week."], "decisions": [],
                              "actions": ["Priya: update the plan", "Rohan: send it"]}
    assert parse_notes("Summary:\n- a\nDecisions:\n- None.\n- NONE")["decisions"] == []
    for bad in ("Title: x\nDecisions:\n- y", ""):
        try: parse_notes(bad); assert False
        except ValueError: pass
    assert len(parse_notes("Summary:\n- a\n- b\n- c\n- d\n- e\n- f")["summary"]) == 5
    assert parse_notes("Summary:\n- a")["title"] == "Meeting"
    print("notes selftest ok")

if __name__ == "__main__":
    if "--selftest" in sys.argv: selftest()
    else: main()
