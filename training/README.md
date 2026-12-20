# Voozi Mini training

Voozi Mini is a small on-device model (Qwen3-1.7B base, MLX 4-bit, about 1.3 GB download) that does two jobs: dictation cleanup (using `voozi_core::prompt::system_prompt`) and meeting notes (using the prompts in `prompts/notes.json`). It is fine-tuned on text written by the local teacher model `gemma4:12b` (through Ollama) and shipped as folder and catalog id `mlx-voozi-mini-1`.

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
