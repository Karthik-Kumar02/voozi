#!/bin/sh
# Builds src-tauri/icons/Assets.car: an Icon Composer AppIcon whose background and bars follow the
# system light/dark appearance on macOS 26 (dark tile #2c2c2e + gold bars, light tile #f4f2ee + dark gold bars).
# Needs a Mac with Xcode 26 or later (actool). Layers come from src-tauri/icons/source/bars-*-1024.png.
set -eu
root="$(cd "$(dirname "$0")/.." && pwd)"
icons="$root/src-tauri/icons"
fail() { echo "mac-icon-variants: $*" >&2; exit 1; }
[ "$(uname)" = Darwin ] || fail "needs macOS"
xcrun --find actool >/dev/null 2>&1 || fail "actool not found: install Xcode 26 or later"
for f in bars-dark-1024.png bars-light-1024.png; do [ -f "$icons/source/$f" ] || fail "missing $icons/source/$f"; done

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
icon="$tmp/AppIcon.icon"
mkdir -p "$icon/Assets" "$tmp/out"
cp "$icons/source/bars-dark-1024.png" "$icons/source/bars-light-1024.png" "$icon/Assets/"
cat > "$icon/icon.json" <<'JSON'
{
  "fill-specializations": [
    { "value": { "solid": "srgb:0.95686,0.94902,0.93333,1.00000" } },
    { "appearance": "dark", "value": { "solid": "srgb:0.17255,0.17255,0.17647,1.00000" } }
  ],
  "groups": [
    {
      "layers": [
        {
          "image-name-specializations": [
            { "value": "bars-light-1024.png" },
            { "appearance": "dark", "value": "bars-dark-1024.png" }
          ],
          "name": "bars"
        }
      ],
      "shadow": { "kind": "neutral", "opacity": 0.5 },
      "translucency": { "enabled": false, "value": 0 }
    }
  ],
  "supported-platforms": { "squares": "shared" }
}
JSON

xcrun actool --compile "$tmp/out" --platform macosx --minimum-deployment-target 11.0 \
  --app-icon AppIcon --output-partial-info-plist "$tmp/partial.plist" \
  --output-format human-readable-text "$icon" || fail "actool failed"
[ -f "$tmp/out/Assets.car" ] || fail "actool produced no Assets.car"
cp "$tmp/out/Assets.car" "$icons/Assets.car"
echo "wrote $icons/Assets.car"
