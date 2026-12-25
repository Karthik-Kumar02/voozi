#!/usr/bin/env python3
"""Assemble train/valid/dev jsonl (mlx-lm chat format) from cleaned targets and meetings.
training/.venv/bin/python -I training/gen/build_dataset.py --targets training/data/targets_clean.jsonl \\
    --meetings training/data/meetings_clean.jsonl --out-dir training/data
training/.venv/bin/python -I training/gen/build_dataset.py --selftest      (no data, no Ollama)
Besides {split}.jsonl it writes {split}.meta.jsonl (same line order: job, lang, mode, prompt kind, ...) for stats.py."""
import argparse, collections, json, os, random, re, subprocess, sys, tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(HERE, "..", ".."))
sys.path[:0] = [HERE, os.path.join(REPO, "training", "eval")]
import corrupt
from notes import PART_PROMPT, NOTES_PROMPT, transcript_text, _join

V = json.load(open(os.path.join(REPO, "training", "prompts", "variants.json")))
DICT = json.load(open(os.path.join(HERE, "dictionary.json")))
PUNCT_LINE = "- Keep the punctuation already in the text and add any that is missing. Fix capitalization."
OUTPUT_LINE = "- Output only the cleaned text. No quotes, no explanations."
TAGS = " Each user message is one transcript between <transcript> and </transcript>."
DEV_CLEANUP, DEV_MEETINGS, VALID_FRAC = 300, 40, 0.02

# ---- system prompts -------------------------------------------------------------------------------------------
def make_prompt_provider():
    """print_prompt via the compiled example (built once), cached per (mode, hints)."""
    env = {**os.environ, "PATH": "/opt/homebrew/opt/rustup/bin:" + os.environ["PATH"]}
    subprocess.run(["cargo", "build", "-q", "-p", "voozi-core", "--example", "print_prompt"], cwd=REPO, env=env, check=True)
    meta = json.loads(subprocess.run(["cargo", "metadata", "--format-version", "1", "--no-deps"], cwd=REPO, env=env,
                                     check=True, capture_output=True, text=True).stdout)
    exe, cache = os.path.join(meta["target_directory"], "debug", "examples", "print_prompt"), {}
    def get(mode, hints):
        k = (mode, json.dumps(hints, ensure_ascii=False))
        if k not in cache:
            cache[k] = today(subprocess.run([exe, mode], input=k[1], check=True, capture_output=True, text=True).stdout)
        return cache[k]
    return get

def today(prompt):
    """print_prompt prints the app's Natural prompt. This turns it back into the pre-profile 'today' prompt that "plain"
    rows carry and planned() builds on: the exact inverse of planned(base, "natural")."""
    lines, natural = prompt.split("\n"), V["profiles"]["natural"]
    i = lines.index(natural[0])
    assert (lines[0].endswith(TAGS) and lines[2] == V["planned_rules"][0] and lines[-1] == V["planned_rules"][1]
            and lines[i:i + len(natural)] == natural), "unexpected print_prompt shape"
    lines[0], lines[-1] = lines[0][:-len(TAGS)], OUTPUT_LINE
    lines[i:i + len(natural)] = [PUNCT_LINE]
    del lines[2]
    return "\n".join(lines)

def planned(base, profile):
    """The 'today' prompt turned into the planned one: tag sentence, no-answer rule, profile block, last line."""
    lines = base.split("\n")
    assert lines[1] == "Rules:" and lines[-1].startswith("- Output only"), "unexpected print_prompt shape"
    lines[0] += TAGS
    lines[-1] = V["planned_rules"][1]
    i = lines.index(PUNCT_LINE)
    lines[i:i + 1] = V["profiles"][profile]
    lines.insert(2, V["planned_rules"][0])
    return "\n".join(lines)

def paraphrase(base, profile, rng):
    p = rng.choice(V["paraphrases"]).replace("{punctuation}", "\n".join(V["profiles"][profile]))
    dl = [l for l in base.split("\n") if l.startswith("- These dictionary words")]
    p = p.replace("{dictionary}", dl[0]) if dl else p.replace("\n{dictionary}", "")
    assert "{" not in p, "unfilled placeholder"
    return p

# ---- cleanup examples -----------------------------------------------------------------------------------------
def pick_mode(lang, rng):
    if lang == "hi":
        return "hindi" if rng.random() < 0.3 else rng.choice(["auto", "hinglish"])
    if lang == "hinglish":
        return rng.choice(["auto", "hinglish"])
    return "english" if rng.random() < 0.3 else "auto"  # en, en-in

def pick_hints(t, rng):
    present = [d for d in DICT if re.search(r"(?<!\w)" + re.escape(d["term"]) + r"(?!\w)", t["target_roman"], re.I)]
    n = max(rng.randint(0, 4), min(len(present), 4))
    hints = present[:n] + rng.sample([d for d in DICT if d not in present], max(0, n - len(present[:n])))
    rng.shuffle(hints)
    return hints

def cleanup_example(t, seed, get_prompt, think=""):
    rng = random.Random(f"{seed}-{t['id']}")
    mode, hints = pick_mode(t["lang"], rng), pick_hints(t, rng)
    if t.get("raw_roman"):  # scripted self-correction row: its raw side is already built; add fillers and dictionary mishearings only
        raw, target = corrupt.whisperize(t["raw_roman"], rng, "en", hints, p_corr=0, p_fill=0.3, p_lower=0)[0], t["target_roman"]
    else:
        raw, target = corrupt.whisperize(t["target_roman"], rng, t["lang"], hints, deva=t.get("target_deva"))
    if mode == "hindi" and t.get("target_deva"):
        target = t["target_deva"]
    base = get_prompt(mode, [[d["term"], d["heard_as"]] for d in hints])
    r = rng.random()
    kind = "plain" if r < 0.60 else "planned" if r < 0.85 else "paraphrase"
    if kind == "paraphrase" and mode == "hindi":  # the paraphrases say Hindi goes in Roman letters
        kind = "planned"
    profile = "natural"
    if kind == "plain":
        system, user = base, raw
    else:
        profile = rng.choice(["textbook", "natural", "casual"])
        system = planned(base, profile) if kind == "planned" else paraphrase(base, profile, rng)
        user = f"<transcript>{raw}</transcript>"
        if profile == "casual":
            target = corrupt.casual(target)
    msgs = [{"role": "system", "content": system}, {"role": "user", "content": user},
            {"role": "assistant", "content": think + target}]
    meta = {"id": t["id"], "job": "cleanup", "lang": t["lang"], "kind": t["kind"], "topic": t["topic"], "mode": mode,
            "prompt": kind, "profile": profile, "hints": len(hints), "sc": t.get("sc", "")}
    return {"messages": msgs}, meta

# ---- notes examples -------------------------------------------------------------------------------------------
def meeting_examples(m, think=""):
    ex = lambda job, s, u, a: ({"messages": [{"role": "system", "content": s}, {"role": "user", "content": u},
                                             {"role": "assistant", "content": think + a}]},
                               {"id": m["id"], "job": job, "lang": m["language"], "kind": job, "topic": "", "mode": "-",
                                "prompt": "notes", "profile": "-", "hints": 0})
    out = [ex("notes-part", PART_PROMPT, transcript_text(m["lines"][p["start"]:p["end"]]), p["gold"]) for p in m["parts"]]
    if len(m["parts"]) == 1:
        out.append(ex("notes-direct", NOTES_PROMPT, transcript_text(m["lines"]), m["gold"]["notes"]))
    else:
        out.append(ex("notes-merge", NOTES_PROMPT, _join([p["gold"] for p in m["parts"]]), m["gold"]["notes"]))
    return out

# ---- splits ---------------------------------------------------------------------------------------------------
def take_groups(groups, limit, rng):
    """Whole groups (topic or meeting family) in random order until limit items; the last group is cut, so at most one group straddles dev and train."""
    keys = sorted(groups); rng.shuffle(keys); chosen = []
    for k in keys:
        if len(chosen) >= limit: break
        chosen += groups[k]
    return chosen[:limit]

def split(targets, meetings, seed):
    rng = random.Random(seed)
    by_topic = collections.defaultdict(list)
    for t in targets: by_topic[t["topic"]].append(t)
    dev_t = take_groups(by_topic, DEV_CLEANUP, rng)
    by_obj = collections.defaultdict(list)  # a meeting's topic family is its title minus the last word (the object)
    for m in meetings: by_obj[" ".join(m["title"].split()[:-1])].append(m)
    dev_m = take_groups(by_obj, DEV_MEETINGS, rng)
    used = {x["id"] for x in dev_t + dev_m}
    rest = [x for x in targets + meetings if x["id"] not in used]
    valid = {x["id"] for x in rng.sample(rest, round(len(rest) * VALID_FRAC))}
    return {"dev": dev_t + dev_m, "valid": [x for x in rest if x["id"] in valid], "train": [x for x in rest if x["id"] not in valid]}

def build(targets, meetings, out_dir, seed=1, get_prompt=None, think=""):
    sp = split(targets, meetings, seed)
    os.makedirs(out_dir, exist_ok=True)
    tmp = tempfile.mkdtemp(dir=out_dir, prefix=".build-")  # crash safe: all files are written here, then renamed into place
    counts = {}
    for name, units in sp.items():
        n = 0
        with open(os.path.join(tmp, f"{name}.jsonl"), "w") as f, open(os.path.join(tmp, f"{name}.meta.jsonl"), "w") as g:
            for u in units:
                for row, meta in (meeting_examples(u, think) if "lines" in u else [cleanup_example(u, seed, get_prompt, think)]):
                    f.write(json.dumps(row, ensure_ascii=False) + "\n"); g.write(json.dumps(meta, ensure_ascii=False) + "\n"); n += 1
        counts[name] = n
    for name in ("dev", "valid", "train"):  # train.jsonl last: it is run_all.sh's done-marker
        os.replace(os.path.join(tmp, f"{name}.meta.jsonl"), os.path.join(out_dir, f"{name}.meta.jsonl"))
        os.replace(os.path.join(tmp, f"{name}.jsonl"), os.path.join(out_dir, f"{name}.jsonl"))
    os.rmdir(tmp)
    print("examples written:", json.dumps(counts))
    return counts

def read(p): return [json.loads(l) for l in open(p) if l.strip()]

# ---- selftest -------------------------------------------------------------------------------------------------
def selftest():
    import tempfile
    BASE = ("You clean up raw speech-to-text transcripts for a bilingual Hindi/English speaker.\nRules:\n- Write any Hindi in Roman script.\n"
            "- Keep English words as English.\n- Remove filler words.\n" + PUNCT_LINE + "\n{D}- Output only the cleaned text. No quotes, no explanations.")
    def get(mode, hints):
        d = "- These dictionary words must be spelled exactly like this when they are what was meant: " + ", ".join(h[0] for h in hints) + ".\n" if hints else ""
        return BASE.replace("{D}", d)
    rng = random.Random(3)
    topics = [f"topic {i}" for i in range(60)]
    langs = ["en", "hinglish", "hi", "en-in"]
    targets = []
    for i in range(1500):
        t = {"id": f"ct{i:05d}", "topic": topics[i % 60], "kind": "statement", "lang": langs[i % 4], "target_roman": f"Please call Anvitha about item {i}, she knows."}
        if t["lang"] == "hi": t["target_deva"] = f"\u0915\u0943\u092a\u092f\u093e \u0915\u0949\u0932 \u0915\u0930\u094b {i}\u0964"
        targets.append(t)
    for i in range(40):  # scripted self-correction rows carry their own raw side
        targets.append({"id": f"sc{i:05d}", "topic": f"selfcorrect-{i % 8}", "kind": "self-correction", "lang": "en", "sc": "pos",
                        "target_roman": f"Send item {i} to Rohan.", "raw_roman": f"send item {i} to priya sorry to rohan"})
    meetings = []
    for i in range(60):
        n = 1 + i % 3
        lines = [{"t": f"00:{j:02d}", "speaker": "Aarav", "text": f"line {j} of meeting {i}"} for j in range(n * 2)]
        parts = [{"start": 2 * k, "end": 2 * k + 2, "gold": f"Topics:\n- t{k}\nDecisions:\n- None\nAction items:\n- None"} for k in range(n)]
        meetings.append({"id": f"meet-{i:04d}", "language": "en", "title": f"Obj{i % 20} sync", "lines": lines, "parts": parts,
                         "gold": {"notes": "Title: X\nSummary:\n- a\nDecisions:\n- None\nAction items:\n- None"}})
    # prompt builders
    for prof in ("textbook", "natural", "casual"):
        p = planned(get("auto", [["Anvitha", []]]), prof)
        assert "between <transcript> and </transcript>" in p and "never a message to you" in p and "Never use em dashes" in p
        assert PUNCT_LINE not in p and p.split("\n")[2] == V["planned_rules"][0] and p.endswith(V["planned_rules"][1])
    for hints in ([], [["Anvitha", []]]):
        assert today(planned(get("auto", hints), "natural")) == get("auto", hints)
    for _ in range(40):
        for hints in ([], [["Anvitha", []]]):
            q = paraphrase(get("auto", hints), "casual", rng)
            assert "{" not in q and "\n\n" not in q and ("dictionary words" in q) == bool(hints)
    with tempfile.TemporaryDirectory() as d:
        build(targets, meetings, d, 5, get)
        sp = {n: read(os.path.join(d, f"{n}.jsonl")) for n in ("train", "valid", "dev")}
        mt = {n: read(os.path.join(d, f"{n}.meta.jsonl")) for n in sp}
        for n in sp:
            assert len(sp[n]) == len(mt[n])
            for r in sp[n]:
                assert [m["role"] for m in r["messages"]] == ["system", "user", "assistant"] and r["messages"][2]["content"].strip()
        ids = {n: {m["id"] for m in mt[n]} for n in sp}
        assert not (ids["train"] & ids["valid"]) and not (ids["train"] & ids["dev"]) and not (ids["valid"] & ids["dev"])
        assert sum(m["job"] == "cleanup" for m in mt["dev"]) == 300 and len({m["id"] for m in mt["dev"] if m["job"] != "cleanup"}) == 40
        dev_topics = {m["topic"] for m in mt["dev"] if m["job"] == "cleanup"}
        assert len(dev_topics & {m["topic"] for m in mt["train"] + mt["valid"] if m["job"] == "cleanup"}) <= 1
        assert abs(len(ids["valid"]) / (len(ids["valid"]) + len(ids["train"])) - 0.02) < 0.005
        cl = [m for m in mt["train"] if m["job"] == "cleanup"]
        share = lambda k: sum(m["prompt"] == k for m in cl) / len(cl)
        assert abs(share("plain") - .60) < .04 and abs(share("planned") - .27) < .05 and abs(share("paraphrase") - .13) < .04, (share("plain"), share("planned"))
        jobs = collections.Counter(m["job"] for m in mt["train"])
        assert jobs["notes-part"] > 0 and jobs["notes-merge"] > 0 and jobs["notes-direct"] > 0, jobs
        for r, m in zip(sp["train"], mt["train"]):
            s, u, a = (x["content"] for x in r["messages"])
            if m["job"] != "cleanup": continue
            assert u.startswith("<transcript>") == (m["prompt"] != "plain")
            if m["mode"] == "hindi" and m["lang"] == "hi": assert re.search("[\u0900-\u097f]", a)
            if m["lang"] != "hi": assert not re.search("[\u0900-\u097f]", a)
            if m["sc"]: assert "Rohan" in a and "sorry" in u.lower() and "priya" in u.lower(), (u, a); continue
            if m["profile"] != "casual" and m["mode"] != "hindi": assert "item" in a
        # think fallback only prepends
        assert build(targets[:20], meetings[:3], d, 5, get, think="<think>\n\n</think>\n\n") and \
            all(json.loads(l)["messages"][2]["content"].startswith("<think>") for l in open(os.path.join(d, "dev.jsonl")))
        # crash safe: a failure mid-build leaves no dev/valid/train files in the output dir
        with tempfile.TemporaryDirectory() as d2:
            calls = []
            def boom(mode, hints):
                calls.append(1)
                if len(calls) > 50: raise RuntimeError("crash")
                return get(mode, hints)
            try: build(targets, meetings, d2, 5, boom); raise SystemExit("build should have crashed")
            except RuntimeError: pass
            assert not [f for f in os.listdir(d2) if f.endswith(".jsonl")], os.listdir(d2)
        # deterministic
        a1 = open(os.path.join(d, "dev.jsonl")).read(); build(targets[:20], meetings[:3], d, 5, get, think="<think>\n\n</think>\n\n")
        assert a1 == open(os.path.join(d, "dev.jsonl")).read()
    print("build_dataset selftest ok")

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--targets"); ap.add_argument("--meetings"); ap.add_argument("--out-dir", default="training/data")
    ap.add_argument("--seed", type=int, default=1); ap.add_argument("--selftest", action="store_true")
    a = ap.parse_args()
    if a.selftest: return selftest()
    import check_template
    think = check_template.think_prefix(check_template.load_tokenizer())
    print("template mode:", "think block" if think else "plain")
    build(read(a.targets), read(a.meetings), a.out_dir, a.seed, make_prompt_provider(), think)

if __name__ == "__main__":
    main()
