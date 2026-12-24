#!/usr/bin/env python3
"""Chat-template check for Qwen3-1.7B (base tokenizer, offline). Run with training/.venv/bin/python -I.
  check_template.py                      probe: does the plain template match? prints the mode build_dataset must use
  check_template.py FILE.jsonl [--n 20]  check n examples of a built file (an assistant starting with a think block is unwrapped)
  check_template.py --selftest           20 synthetic examples against the real tokenizer
Rule: apply_chat_template(system,user,assistant) == apply_chat_template(system,user, add_generation_prompt, enable_thinking=False) + target + "<|im_end|>\\n"."""
import glob, json, os, random, sys

REV = "70d244cc86ccca08cf5af4e1e306ecf908b1ad5e"
THINK = "<think>\n\n</think>\n\n"

def load_tokenizer():
    os.environ["HF_HUB_OFFLINE"] = "1"
    from transformers import AutoTokenizer
    snap = glob.glob(os.path.expanduser(f"~/.cache/huggingface/hub/models--Qwen--Qwen3-1.7B/snapshots/{REV}"))
    return AutoTokenizer.from_pretrained(snap[0])

def matches(tok, system, user, content):
    """content is exactly what goes in the assistant message; the target is content without a leading think block."""
    target = content[len(THINK):] if content.startswith(THINK) else content
    full = tok.apply_chat_template([{"role": "system", "content": system}, {"role": "user", "content": user},
                                    {"role": "assistant", "content": content}], tokenize=False)
    pre = tok.apply_chat_template([{"role": "system", "content": system}, {"role": "user", "content": user}],
                                  tokenize=False, add_generation_prompt=True, enable_thinking=False)
    return full == pre + target + "<|im_end|>\n"

def think_prefix(tok):
    """'' when the plain template matches the generation prompt, else the think block (which must then match)."""
    probes = [("sys", "hello there", "Hello there."), ("Rules.", "<transcript>ok</transcript>", "Ok.")]
    if all(matches(tok, s, u, t) for s, u, t in probes):
        return ""
    assert all(matches(tok, s, u, THINK + t) for s, u, t in probes), "neither plain nor think-block template matches"
    return THINK

def check_file(tok, path, n=20):
    rows = [json.loads(l) for l in open(path)]
    pick = random.Random(1).sample(rows, min(n, len(rows)))
    bad = [i for i, r in enumerate(pick) if not matches(tok, *(m["content"] for m in r["messages"]))]
    assert not bad, f"{len(bad)} of {len(pick)} examples do not match the generation prompt"
    return len(pick)

def selftest():
    tok = load_tokenizer()
    mode = think_prefix(tok)
    ex = [(f"System rules {i}.\n- a\n- b", f"<transcript>raw text number {i}</transcript>", f"Clean text number {i}.") for i in range(20)]
    ex += [("s", "नमस्ते दोस्त", "नमस्ते, दोस्त।")]
    assert all(matches(tok, s, u, mode + t) for s, u, t in ex)
    print(f"check_template selftest ok: {len(ex)} examples, mode={'think block' if mode else 'plain'}")

if __name__ == "__main__":
    a = sys.argv[1:]
    if "--selftest" in a:
        selftest()
    else:
        tok = load_tokenizer()
        if a and not a[0].startswith("-"):
            n = int(a[a.index("--n") + 1]) if "--n" in a else 20
            print(f"template ok on {check_file(tok, a[0], n)} examples of {a[0]}")
        else:
            m = think_prefix(tok)
            print("think" if m else "plain")
