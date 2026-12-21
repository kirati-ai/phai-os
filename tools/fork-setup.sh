#!/bin/sh
# tools/fork-setup.sh: on a fresh clone or fork of phai-os alone, puts the copies in vendor/ beside it, where Phai OS's
# manifests read them: vendor/phai-studio as ../phai-studio, vendor/phai-phs as ../phai-phs, vendor/phai-sql as
# ../phai-sql. Then `cargo build` works with no other repository fetched (vendor/README.md).
#
#   git clone https://github.com/kirati-ai/phai-os && cd phai-os && sh tools/fork-setup.sh && cargo build
#
# Why sister folders and not paths into vendor/: tools/vendor-sync.sh says (one copy of each crate per build, in every
# Phai repository). What is already beside phai-os is never touched: a real checkout of phai-studio stays the one read.
# Run it again after pulling a newer vendor/: the copies it made itself (they carry .phai-vendor-copy) are made again.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
garden=$(dirname "$root")
name=$(basename "$root")

for repo in phai-studio phai-phs phai-sql; do
	src=$root/vendor/$repo
	dest=$garden/$repo
	if [ -e "$dest" ] && [ ! -f "$dest/.phai-vendor-copy" ]; then
		echo "fork-setup: $dest is there already (a checkout of its own): left as it is"
		continue
	fi
	rm -rf "$dest"
	cp -R "$src" "$dest"
	echo "copied by phai-os/tools/fork-setup.sh from $name/vendor/$repo; made again by running it, never edited" > "$dest/.phai-vendor-copy"
	# The copies reach phai-os as ../phai-os (its name on GitHub): a clone under another name is named in them instead.
	if [ "$name" != phai-os ]; then
		find "$dest" -name Cargo.toml -exec sed -i "s#/phai-os/#/$name/#g" {} +
	fi
	echo "fork-setup: $dest made from vendor/$repo"
done
echo "fork-setup: ready; cargo build (cargo fetches the crates.io crates once, listed in vendor/CRATES-IO.txt)"
