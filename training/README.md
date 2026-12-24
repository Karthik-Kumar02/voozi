# Voozi Mini training

Voozi Mini is a small on-device model (Qwen3-1.7B base, MLX 4-bit, 980 MB) for dictation cleanup, using `voozi_core::prompt::system_prompt`. It is fine-tuned on text written by a local teacher model (Gemma 4 12B) and shipped as folder and catalog id `mlx-voozi-mini-1`. The meeting notes code in this folder is unused: Voozi does not do meeting notes.

## Layout

- `setup.sh`, `requirements.txt`: make `.venv` with `mlx-lm`. Run `./setup.sh` once.
- `prompts/`: `notes.json` (meeting prompts, verbatim), `variants.json` (cleanup prompt variants).
- `eval/`: eval kit.
  - `hard_cases.json` and `score.py`: the 45 hard cleanup cases and their scorer (`python3 -I eval/score.py --selftest`).
  - `harness.py`: `python3 -I eval/harness.py --url U --token T --prompt today|planned --cases <json> --label L` writes `eval/results/L/<cases>-<prompt>.json`.
  - `serve.sh <model dir> <port>`: clones the model folder, starts `src-tauri/engines/mac/voozi-engine`, prints `URL=... TOKEN=... PID=...`, and cleans up on exit. Needs the engine built first (`scripts/build-engine-mac.sh`).
  - `sampler.py`: peak memory sampler for the engine process.
- Cleanup prompt text: `echo '[]' | cargo run -q -p voozi-core --example print_prompt -- auto`.

## Rebuild end to end

The commands arrive with the later tasks (data generation with the teacher, template check, LoRA training, fuse and quantize, then the gate). Follow the plan in order and run the gate (`eval/gate.sh`) last. Use `training/.venv/bin/python -I` for scripts that import `mlx_lm`, plain `python3 -I` otherwise.

## Data rules

- No user text: the user's history and dictionary never enter this repo, the data folder or any training file.
- No Claude output: all synthetic text comes from the local teacher (`gemma4:12b`) only.
- Blind test sets (`eval/blind/*.json`) are sealed. Only `eval/gate.sh` and the contamination check read them; nobody opens them by hand or trains on them.
- `.venv`, `data`, `runs`, `out` and `eval/results/*/outputs*` are git-ignored.

## Ship gate result (2026-12-25): PASS

Model `r16-1e4-sc35-q4` (run `r16-1e4-sc`, iteration 3500, 4-bit). Check it again with `eval/gate.sh <model dir> <label> --dictation`.

| Check | Bar | Voozi Mini |
| --- | --- | --- |
| Hard score, fails | >= 60, <= 5 | 83.0, 1 |
| Blind cleanup score, fails | >= 60, <= 15 | 78.2, 2 |
| Spike pass, final punctuation | >= 14/15, >= 14 | 14/15, 15 |
| Instructions | 12/12 | 12/12 |
| Looping outputs | 0 | 0 |
| Size | <= 1300 MB | 980 MB |
| Peak memory | <= 2048 MB | 1605 MB |
| Median cleanup | <= 0.3 s | 0.20 s |
| Real speech A/B vs E2B (`eval/ab.py`) | wins + ties >= 60% of 30 | 10 wins, 5 losses, 3 ties, 12 identical |
