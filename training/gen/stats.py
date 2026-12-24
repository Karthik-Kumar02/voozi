#!/usr/bin/env python3
"""training/data/STATS.md from the built data: counts by job, language, kind, prompt mix, drop rates, 20 random train examples.
python3 -I training/gen/stats.py [--data training/data]      (example text is made up; the file is git-ignored)"""
import argparse, collections, json, os, random

def read(p): return [json.loads(l) for l in open(p) if l.strip()] if os.path.exists(p) else []

def table(title, counter, total):
    return f"\n### {title}\n" + "".join(f"- {k}: {v} ({100 * v / max(total, 1):.1f}%)\n" for k, v in sorted(counter.items(), key=lambda x: -x[1]))

def main():
    ap = argparse.ArgumentParser(); ap.add_argument("--data", default="training/data"); a = ap.parse_args()
    d = a.data
    out = ["# Voozi Mini dataset stats\n"]
    con = json.load(open(os.path.join(d, "contamination.json"))) if os.path.exists(os.path.join(d, "contamination.json")) else {}
    for k, v in con.items():
        out.append(f"- {k}: in {v['in']}, kept {v['kept']}, eval overlap dropped {v['eval_overlap']} ({100 * v['eval_overlap'] / max(v['in'], 1):.1f}%), "
                   f"near-duplicates dropped {v['near_dup']} ({100 * v['near_dup'] / max(v['in'], 1):.1f}%)")
    for split in ("train", "valid", "dev"):
        meta, rows = read(os.path.join(d, f"{split}.meta.jsonl")), read(os.path.join(d, f"{split}.jsonl"))
        out.append(f"\n## {split}: {len(rows)} examples")
        cl = [m for m in meta if m["job"] == "cleanup"]
        out.append(table("by job", collections.Counter(m["job"] for m in meta), len(meta)))
        out.append(table("language", collections.Counter(m["lang"] for m in meta), len(meta)))
        out.append(table("cleanup kind", collections.Counter(m["kind"] for m in cl), len(cl)))
        sc = [m for m in cl if m["kind"] == "self-correction"]
        out.append(f"\n### self-correction (scripted)\n- rows: {len(sc)} ({100 * len(sc) / max(len(cl), 1):.1f}% of cleanup, {100 * len(sc) / max(len(meta), 1):.1f}% of all)\n"
                   f"- positive (marker removed): {sum(m.get('sc') == 'pos' for m in sc)}, negative (marker words kept): {sum(m.get('sc') == 'neg' for m in sc)}\n"
                   + "".join(f"- {lg}: {c}\n" for lg, c in sorted(collections.Counter(m['lang'] for m in sc).items())))
        out.append(table("cleanup language mode", collections.Counter(m["mode"] for m in cl), len(cl)))
        out.append(table("cleanup prompt mix", collections.Counter(m["prompt"] for m in cl), len(cl)))
        out.append(table("cleanup profile (planned and paraphrase)", collections.Counter(m["profile"] for m in cl if m["prompt"] != "plain"),
                         sum(m["prompt"] != "plain" for m in cl)))
        out.append(table("hints per example", collections.Counter(str(m["hints"]) for m in cl), len(cl)))
        if split == "train":
            out.append("\n## 20 random train examples (made-up text)\n")
            for i in sorted(random.Random(1).sample(range(len(rows)), min(20, len(rows)))):
                s, u, asst = (m["content"] for m in rows[i]["messages"])
                out.append(f"### {i} {meta[i]['job']} {meta[i]['lang']} {meta[i]['prompt']} {meta[i]['profile']}\nsystem (first line): {s.splitlines()[0]}\n"
                           f"user:\n```\n{u}\n```\nassistant:\n```\n{asst}\n```\n")
    open(os.path.join(d, "STATS.md"), "w").write("\n".join(out) + "\n")
    print("wrote", os.path.join(d, "STATS.md"))

if __name__ == "__main__":
    main()
