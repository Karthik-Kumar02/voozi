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

Run from the repo root on an Apple Silicon Mac. A rebuild gives a close match, not an identical file: the shipped run made its meeting rows in three batches (seeds 11, 12 and 13).

1. `training/setup.sh`: Python tools. Then `hf download Qwen/Qwen3-1.7B --revision 70d244cc86ccca08cf5af4e1e306ecf908b1ad5e` for the base model; the training scripts work offline and read it from the Hugging Face cache.
2. `sh training/gen/run_all.sh`: training data. Needs Ollama serving `gemma4:12b`; about 10 to 12 hours.
3. `training/train/train.sh r16-1e4-sc 16 1e-4`: training. It saves a checkpoint every 500 iterations. The shipped run became unstable at about iteration 3,880 and was stopped soon after 4,040, so the checkpoint from iteration 3,500 was used.
4. Take that checkpoint and build the 4-bit model:

   ```bash
   cd training/runs && mkdir -p r16-1e4-sc35
   cp r16-1e4-sc/adapter_config.json r16-1e4-sc35/
   cp r16-1e4-sc/0003500_adapters.safetensors r16-1e4-sc35/adapters.safetensors
   cd ../.. && training/train/convert.sh r16-1e4-sc35 4
   ```
5. `scripts/build-engine-mac.sh`, then `training/eval/gate.sh training/out/r16-1e4-sc35-q4 <label> --dictation`: the ship gate.

Scripts that import `mlx_lm` run with `training/.venv/bin/python -I`, all others with plain `python3 -I`.

## Data rules

- No user text: the user's history and dictionary never enter this repo, the data folder or any training file.
- No Claude output: synthetic text comes from the local teacher (`gemma4:12b`) or from our own scripts (`gen/selfcorrect.py`).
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
