#!/usr/bin/env python3
"""Blind A/B of two cleanup models on the user's own dictation history.
prepare: ab.py --history history.json --dict dictionary.json --a <Voozi Mini dir> --b <other dir> [--n 30] [--lang auto]
judge:   ab.py --judge      (1, 2, t = tie, q = stop and carry on later)
User text lives only in the per-user temp folder and is deleted after the last answer; only counts are printed.
Bar: (Mini wins + ties) / pairs >= 0.60. Identical outputs count as ties and are not shown."""
import argparse, json, os, random, shutil, signal, subprocess, sys

HERE = os.path.dirname(os.path.abspath(__file__)); REPO = os.path.dirname(os.path.dirname(HERE))
# not $TMPDIR: prepare and judge may run from shells with different values
WORK = os.path.join(subprocess.check_output(["getconf", "DARWIN_USER_TEMP_DIR"], text=True).strip(), "voozi-ab")
PAIRS = os.path.join(WORK, "pairs.json")

def pick(items, n, rng):
    raws = list(dict.fromkeys(r for i in items if len((r := (i.get("raw") or "").strip()).split()) >= 4))
    return rng.sample(raws, min(n, len(raws)))

def tally(pairs):
    c = {"a": 0, "b": 0, "tie": 0, "identical": 0}
    for p in pairs: c[p["verdict"]] += 1
    good = c["a"] + c["tie"] + c["identical"]
    return c, good * 100 >= 60 * len(pairs) > 0

def save(pairs):
    tmp = PAIRS + ".new"
    with open(tmp, "w") as f: json.dump(pairs, f, ensure_ascii=False)
    os.replace(tmp, PAIRS)

def clean_all(model, port, raws, lang, dic):
    srv = subprocess.Popen(["bash", os.path.join(HERE, "serve.sh"), model, str(port)], stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, start_new_session=True)
    try:
        line = srv.stdout.readline()
        if not line.startswith("URL="): sys.exit(f"engine did not start for {os.path.basename(model)}\n{srv.stderr.read()}")  # stderr is hidden otherwise: stopping the engine also prints ENGINE FAILED
        kv = dict(x.split("=", 1) for x in line.split())
        r = subprocess.run([os.path.join(REPO, "target/release/examples/ab_clean"), lang, dic], input=json.dumps(raws), text=True,
                           stdout=subprocess.PIPE, env={**os.environ, "AB_URL": kv["URL"], "AB_TOKEN": kv["TOKEN"]})
        if r.returncode: sys.exit(f"cleanup failed for {os.path.basename(model)}")
        return json.loads(r.stdout)
    finally:
        try: os.killpg(srv.pid, signal.SIGTERM)
        except ProcessLookupError: pass
        srv.wait()

def prepare(a):
    if os.path.exists(PAIRS): sys.exit(f"{PAIRS} already exists: judge it, or delete the folder first")
    env = {**os.environ, "PATH": "/opt/homebrew/opt/rustup/bin:" + os.environ["PATH"]}
    subprocess.run(["cargo", "build", "-q", "--release", "-p", "voozi-core", "--example", "ab_clean"], cwd=REPO, env=env, check=True)
    rng = random.SystemRandom()
    raws = pick(json.load(open(a.history))["items"], a.n, rng)
    if len(raws) < a.n: print(f"only {len(raws)} usable dictations")
    A = clean_all(a.a, a.port, raws, a.lang, a.dict); B = clean_all(a.b, a.port, raws, a.lang, a.dict)
    assert len(A) == len(B) == len(raws)
    os.makedirs(WORK, mode=0o700, exist_ok=True)
    pairs = [{"raw": r, "a": x, "b": y, "first": rng.choice("ab"), "verdict": "identical" if x == y else None} for r, x, y in zip(raws, A, B)]
    save(pairs)
    print(f"{len(pairs)} pairs ready, {sum(p['verdict'] is None for p in pairs)} to judge, {sum(p['verdict'] is not None for p in pairs)} identical")

def judge():
    if not os.path.exists(PAIRS): sys.exit("no pairs: run the prepare step first")
    pairs = json.load(open(PAIRS)); todo = [p for p in pairs if p["verdict"] is None]
    for i, p in enumerate(todo, 1):
        one, two = p["first"], "b" if p["first"] == "a" else "a"
        print(f"\n--- {i} of {len(todo)} ---\nYou said:  {p['raw']}\n\nOption 1:  {p[one]}\n\nOption 2:  {p[two]}\n")
        while True:
            try: k = input("Better? 1, 2, t (tie), q (stop for now): ").strip().lower()
            except (EOFError, KeyboardInterrupt): k = "q"
            if k in ("1", "2", "t", "q"): break
        if k == "q": print("\nSaved. Run the same command to carry on."); return
        p["verdict"] = {"1": one, "2": two, "t": "tie"}[k]; save(pairs)
    c, ok = tally(pairs)
    print(f"\nMini wins {c['a']}, other wins {c['b']}, ties {c['tie']}, identical {c['identical']}, pairs {len(pairs)}\nREAL SPEECH A/B {'PASS' if ok else 'FAIL'} (bar: wins + ties >= 60%)")
    shutil.rmtree(WORK)

def selftest():
    v = lambda *xs: [{"verdict": x} for x in xs]
    assert tally(v("a", "tie", "identical", "b", "b"))[1] and not tally(v("a", "a", "b", "b"))[1] and not tally([])[1]
    got = pick([{"raw": "one two three"}, {"raw": "a b c d"}, {"raw": " a b c d "}, {"raw": None}], 5, random.Random(1))
    assert got == ["a b c d"]
    print("ok")

ap = argparse.ArgumentParser()
for f in ("--history", "--dict", "--a", "--b"): ap.add_argument(f)
ap.add_argument("--n", type=int, default=30); ap.add_argument("--lang", default="auto"); ap.add_argument("--port", type=int, default=8096)
ap.add_argument("--judge", action="store_true"); ap.add_argument("--selftest", action="store_true")
a = ap.parse_args()
if a.selftest: selftest()
elif a.judge: judge()
elif all((a.history, a.dict, a.a, a.b)): prepare(a)
else: ap.error("prepare needs --history, --dict, --a and --b")
