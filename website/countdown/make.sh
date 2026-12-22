#!/bin/sh
# Makes the site in folder $1 (a copy, never the site itself) the countdown: its one page with the comments people leave
# (kept by Phai SQL), every other address of the site going to it. The open site's parts go beside the copy.
# tools/deploy.sh --countdown runs it. PHAI_SQL: phai-sql's folder.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
to=$(cd "$1" && pwd)
[ "$to" != "$(dirname "$here")" ] || { echo "countdown/make.sh: $to is the site itself" >&2; exit 1; }
aside=$to/../open-site
mkdir "$aside"
mv "$to/pages" "$to/layouts" "$to/parts" "$to/public" "$to/src/site.rs" "$aside/"
rm -rf "$to/closed" "$to/countdown"
mkdir -p "$to/public/fonts"
cp -r "$here/pages" "$to/pages"
cp "$here/src/site.rs" "$to/src/site.rs"
cp "$here/public/"* "$aside/public/logo.svg" "$to/public/"
cp "$aside/public/fonts/"*.ttf "$to/public/fonts/"
cp "$aside/public/shots/grove-grove-still.webp" "$to/public/grove-still.webp"
sed -i "s|^\[dependencies\]|[dependencies]\nphai-sql = { path = \"${PHAI_SQL:-D:/Project.Rust/phai-sql}\", default-features = false }|" "$to/Cargo.toml"
