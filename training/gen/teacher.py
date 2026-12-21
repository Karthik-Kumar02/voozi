#!/usr/bin/env python3
"""The local teacher: Gemma 4 12B (instruction tuned), run locally. No other model writes training text.
Default backend: MLX through `mlx_lm.server` (training/gen/teacher_server.sh, port 8098). Set TEACHER_BACKEND=ollama for the old
Ollama gemma4:12b path. ask(prompt) -> dict (json_mode) or str. `python3 -I training/gen/teacher.py --selftest` needs no server."""
import json, os, re, sys, time, urllib.request

BACKEND = os.environ.get("TEACHER_BACKEND", "mlx")
URL = "http://127.0.0.1:11434/api/chat" if BACKEND == "ollama" else "http://127.0.0.1:8098/v1/chat/completions"
MODEL = "gemma4:12b" if BACKEND == "ollama" else "mlx-community/gemma-4-12B-it-4bit"

def _post(body):
    req = urllib.request.Request(URL, json.dumps(body).encode(), {"Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=600) as r:
        return json.load(r)

def _json(text):  # mlx_lm.server has no JSON mode: take the outermost {...} of the reply (fences and chatter allowed)
    a, b = text.find("{"), text.rfind("}")
    return json.loads(text[a:b + 1])

def ask(prompt, temperature=0.9, json_mode=True, max_tokens=None):
    if BACKEND == "ollama":
        body = {"model": MODEL, "stream": False, "think": False, "options": {"temperature": temperature},
                "messages": [{"role": "user", "content": prompt}]}
        if max_tokens:
            body["options"]["num_predict"] = max_tokens
        if json_mode:
            body["format"] = "json"
    else:  # thinking is switched off in the server (--chat-template-args), see teacher_server.sh
        body = {"model": MODEL, "stream": False, "temperature": temperature, "max_tokens": max_tokens or 4096,
                "messages": [{"role": "user", "content": prompt + ("\n\nReply with one JSON object only, no other text." if json_mode else "")}]}
    err = None
    for attempt in range(3):
        try:
            r = _post(body)
            if BACKEND == "ollama":
                text, cut = r["message"]["content"], r.get("done_reason") == "length"
            else:
                ch = r["choices"][0]; text, cut = ch["message"]["content"], ch.get("finish_reason") == "length"
            if not json_mode and cut:  # the token cap cut a line: drop the partial one
                text = text.rsplit("\n", 1)[0]
            return _json(text) if json_mode else text
        except Exception as e:  # network, bad status, bad JSON: all retried
            err = e
            time.sleep(attempt)
    raise RuntimeError(f"teacher failed 3 times: {err}")

def selftest():
    global _post, BACKEND, MODEL
    def reply(text, cut=False):
        if BACKEND == "ollama":
            return {"message": {"content": text}, "done_reason": "length" if cut else "stop"}
        return {"choices": [{"message": {"content": text}, "finish_reason": "length" if cut else "stop"}]}
    for backend in ("mlx", "ollama"):
        BACKEND = backend; MODEL = "gemma4:12b" if backend == "ollama" else "mlx-community/gemma-4-12B-it-4bit"
        calls = []
        def flaky(body):
            calls.append(body)
            if len(calls) < 3:
                raise OSError("down")
            return reply('Sure:\n```json\n{"items": []}\n```')
        _post = flaky
        assert ask("hi") == {"items": []} and len(calls) == 3
        if backend == "ollama":
            assert calls[0]["think"] is False and calls[0]["format"] == "json" and calls[0]["model"] == "gemma4:12b"
        else:
            assert calls[0]["model"] == MODEL and calls[0]["max_tokens"] == 4096 and "JSON" in calls[0]["messages"][0]["content"]
        _post = lambda b: reply("plain")
        assert ask("hi", json_mode=False) == "plain"
        seen = []
        _post = lambda b: seen.append(b) or reply("x")
        ask("hi", json_mode=False, max_tokens=50); ask("hi", json_mode=False)
        if backend == "ollama":
            assert seen[0]["options"]["num_predict"] == 50 and "num_predict" not in seen[1]["options"]
        else:
            assert seen[0]["max_tokens"] == 50 and "JSON" not in seen[1]["messages"][0]["content"]
        _post = lambda b: reply("a\nb\nc par", cut=True)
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
