#!/bin/bash
# Creates training/.venv and installs requirements.txt. Downloads packages (mlx-lm and its dependencies).
set -euo pipefail
cd "$(dirname "$0")"
python3 -m venv .venv
.venv/bin/python -m pip install -r requirements.txt
