#!/bin/sh
# Writes public/themes.css and public/themes.js from Phai Studio's phai-theme (Phai OS's twelve looks and the theme
# packs they wear), so the site's themes are the desktop's and never typed again by hand. phai-theme has no
# dependencies: it is compiled here with rustc alone, with tools/themes.rs beside it (nothing downloaded).
# Which phai-theme: PHAI_THEME, else Phai Studio beside phai-os (the mother), else phai-os's vendor/ copy.
set -eu
cd "$(dirname "$0")/.."
here=$(pwd)
theme=${PHAI_THEME:-}
for t in "$here/../../phai-studio/crates/phai-theme" "$here/../vendor/phai-studio/crates/phai-theme"; do
    [ -n "$theme" ] || { [ -f "$t/src/lib.rs" ] && theme=$t; } || true
done
[ -n "$theme" ] || { echo "themes.sh: no phai-theme found (set PHAI_THEME)" >&2; exit 1; }
w=$(mktemp -d)
trap 'rm -rf "$w"' EXIT
command -v cygpath >/dev/null && wn=$(cygpath -m "$w") || wn=$w
rustc --edition 2021 --crate-type rlib --crate-name phai_theme -O "$theme/src/lib.rs" --out-dir "$wn"
rustc --edition 2021 -O tools/themes.rs --extern phai_theme="$wn/libphai_theme.rlib" -L "$wn" -o "$wn/themes"
"$w/themes" public/themes.css public/themes.js
echo "from $theme"
