#!/usr/bin/env bash
# Stages the shared start page into an app's built web folder (kitchen-web `web/start/`):
#
#   stage.sh DIST APP_JSON
#
# - copies index.html, start.css, start.js and ../{isolate-sw,kitchen-transport,files}.js into
#   DIST (the start page loads the last two before the app's own scripts);
# - writes each .wasm and .js under DIST compressed twice: `.br` (a kitchen server sends it with
#   Content-Encoding) and `.gz` (start.js inflates it where the host sends files as they are);
# - writes DIST/app.json from APP_JSON with the app module's sizes filled in (`app.bytes`, `.br`,
#   `.gz`), which the progress bar shows.
#
# Needs brotli, gzip and python3. An app's build finds this folder with
#   cargo metadata --format-version 1 | jq -r '.packages[] | select(.name == "kitchen-web") | .manifest_path'
set -euo pipefail
[ $# -eq 2 ] || { echo "usage: stage.sh DIST APP_JSON" >&2; exit 2; }
dist=$1
app_json=$2
here=$(cd "$(dirname "$0")" && pwd)
command -v brotli > /dev/null || { echo "brotli not found" >&2; exit 1; }
command -v python3 > /dev/null || { echo "python3 not found" >&2; exit 1; }

cp "$here/index.html" "$here/start.css" "$here/start.js" "$here/../isolate-sw.js" \
    "$here/../kitchen-transport.js" "$here/../files.js" "$dist/"
find "$dist" \( -name '*.wasm' -o -name '*.js' \) -type f | while read -r f; do
    brotli -f -q 11 "$f" -o "$f.br"
    gzip -9 -k -f -n "$f"
done

python3 - "$dist" "$app_json" << 'EOF'
import json, os, sys
dist, src = sys.argv[1], sys.argv[2]
with open(src) as f:
    app = json.load(f)
wasm = os.path.normpath(os.path.join(dist, app["app"]["wasm"]))
size = lambda p: os.path.getsize(p) if os.path.exists(p) else None
app["app"].update(bytes=size(wasm), br=size(wasm + ".br"), gz=size(wasm + ".gz"))
with open(os.path.join(dist, "app.json"), "w") as f:
    json.dump(app, f, indent=2)
    f.write("\n")
EOF
echo "start page staged in $dist"
