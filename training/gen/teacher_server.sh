#!/bin/bash
# Starts the teacher: Gemma 4 12B (MLX 4-bit) behind mlx_lm.server on 127.0.0.1:8098, thinking off, 3 requests decoded at once.
# usage: teacher_server.sh   (foreground; stop it with Ctrl-C or kill)
set -euo pipefail
TRAIN=$(cd "$(dirname "$0")/.." && pwd)
exec "$TRAIN/.venv/bin/python" -I -m mlx_lm.server --model mlx-community/gemma-4-12B-it-4bit --host 127.0.0.1 --port 8098 \
  --chat-template-args '{"enable_thinking": false}' --decode-concurrency 3 --prompt-concurrency 3 --max-tokens 4096
