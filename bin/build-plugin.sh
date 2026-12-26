#!/bin/bash
# Builds the public plugin zip (Chrome Web Store + GitHub release). No key inside:
# the plugin gets the owner's key from groupstats.fullstackpartner.com when they are logged in there.
set -euo pipefail
cd "$(dirname "$0")/.."
VER=$(python3 -c 'import json; print(json.load(open("extension/manifest.json"))["version"])')
OUT=${1:-dist}
TMP=$(mktemp -d)
cp extension/*.js extension/*.json extension/*.html extension/*.png "$TMP/"
echo "self.FBG_CONFIG = { server: 'https://groupstats.fullstackpartner.com', token: '' };" > "$TMP/config.js"
mkdir -p "$OUT"
rm -f "$OUT/group-stats-plugin-$VER.zip"
python3 -c 'import sys, os, zipfile
src, dst = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(dst, "w", zipfile.ZIP_DEFLATED) as z:
    for f in sorted(os.listdir(src)): z.write(os.path.join(src, f), f)' "$TMP" "$OUT/group-stats-plugin-$VER.zip"
rm -rf "$TMP"
echo "$OUT/group-stats-plugin-$VER.zip"
