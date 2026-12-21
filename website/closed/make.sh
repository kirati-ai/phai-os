#!/bin/sh
# Makes the site in folder $1 (a copy, never the site itself) the closed one: every page is closed/index.phs, and of
# public/ only what that page shows. The open site's parts go beside the copy, so they are not in what is packed.
# tools/deploy.sh --closed runs it.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
to=$(cd "$1" && pwd)
[ "$to" != "$(dirname "$here")" ] || { echo "closed/make.sh: $to is the site itself" >&2; exit 1; }
aside=$to/../open-site
mkdir "$aside"
mv "$to/pages" "$to/layouts" "$to/parts" "$to/public" "$aside/"
mkdir -p "$to/pages" "$to/public/fonts"
for p in "$aside"/pages/*.phs; do cp "$here/index.phs" "$to/pages/$(basename "$p")"; done
cp "$here/closed.css" "$aside/public/logo.svg" "$to/public/"
cp "$aside/public/fonts/"*.ttf "$to/public/fonts/"
cp "$aside/public/shots/grove-grove-still.webp" "$to/public/grove.webp"
