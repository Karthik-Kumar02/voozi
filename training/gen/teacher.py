#!/usr/bin/env python3
"""The local teacher: gemma4:12b through Ollama. No other model writes training text.
ask(prompt) -> dict (json_mode) or str. `python3 -I training/gen/teacher.py --selftest` needs no Ollama."""
import json, sys, time, urllib.request

URL = "http://127.0.0.1:11434/api/chat"
MODEL = "gemma4:12b"

def _post(body):
    req = urllib.request.Request(URL, json.dumps(body).encode(), {"Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=600) as r:
        return json.load(r)

def ask(prompt, temperature=0.9, json_mode=True, max_tokens=None):
    body = {"model": MODEL, "stream": False, "think": False, "options": {"temperature": temperature},
            "messages": [{"role": "user", "content": prompt}]}
    if max_tokens:
        body["options"]["num_predict"] = max_tokens
    if json_mode:
        body["format"] = "json"
    err = None
    for attempt in range(3):
        try:
            r = _post(body)
            text = r["message"]["content"]
            if not json_mode and r.get("done_reason") == "length":  # the token cap cut a line: drop the partial one
                text = text.rsplit("\n", 1)[0]
            return json.loads(text) if json_mode else text
        except Exception as e:  # network, bad status, bad JSON: all retried
            err = e
            time.sleep(attempt)
    raise RuntimeError(f"teacher failed 3 times: {err}")

def selftest():
    global _post
    calls = []
    def flaky(body):
        calls.append(body)
        if len(calls) < 3:
            raise OSError("down")
        return {"message": {"content": '{"items": []}'}}
    _post = flaky
    assert ask("hi") == {"items": []} and len(calls) == 3
    assert calls[0]["think"] is False and calls[0]["format"] == "json" and calls[0]["model"] == "gemma4:12b" and calls[0]["think"] is False
    _post = lambda b: {"message": {"content": "plain"}}
    assert ask("hi", json_mode=False) == "plain"
    seen = []
    _post = lambda b: seen.append(b) or {"message": {"content": "x"}}
    ask("hi", json_mode=False, max_tokens=50); ask("hi", json_mode=False)
    assert seen[0]["options"]["num_predict"] == 50 and "num_predict" not in seen[1]["options"]
    _post = lambda b: {"message": {"content": "a\nb\nc par"}, "done_reason": "length"}
    assert ask("hi", json_mode=False, max_tokens=5) == "a\nb"
    def dead(b): raise OSError("down")
    _post = dead
    try:
        ask("hi")
    except RuntimeError:
        pass
    else:
        raise AssertionError("should give up after 3 tries")
    print("teacher selftest ok")

if __name__ == "__main__":
    if "--selftest" in sys.argv:
        selftest()
