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

def ask(prompt, temperature=0.9, json_mode=True):
    body = {"model": MODEL, "stream": False, "think": False, "options": {"temperature": temperature},
            "messages": [{"role": "user", "content": prompt}]}
    if json_mode:
        body["format"] = "json"
    err = None
    for attempt in range(3):
        try:
            text = _post(body)["message"]["content"]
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
    assert calls[0]["think"] is False and calls[0]["format"] == "json" and calls[0]["model"] == "gemma4:12b"
    _post = lambda b: {"message": {"content": "plain"}}
    assert ask("hi", json_mode=False) == "plain"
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
