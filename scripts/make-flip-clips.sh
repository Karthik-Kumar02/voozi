#!/bin/sh
# Synthetic clips for the flips clip gate: <out>/<id>.wav and <out>/refs.tsv from clips.tsv.
# The WAVs come from the macOS voices and are never committed.
set -eu
[ $# -eq 1 ] || { echo "usage: $0 <out dir>" >&2; exit 2; }
out=$1
clips="$(dirname "$0")/../crates/core/tests/fixtures/flips/clips.tsv"
mkdir -p "$out"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
voices=$(say -v '?')
: > "$out/refs.tsv"
tab=$(printf '\t')
while IFS=$tab read -r id voice setting text; do
    printf '%s\n' "$voices" | grep -q "^$voice " || { echo "voice $voice is not installed (see: say -v '?')" >&2; exit 1; }
    say -v "$voice" -o "$tmp/$id.aiff" -- "$text"
    afconvert -f WAVE -d LEI16@16000 -c 1 "$tmp/$id.aiff" "$out/$id.wav"
    printf '%s\t%s\t%s\n' "$id" "$setting" "$text" >> "$out/refs.tsv"
done < "$clips"
