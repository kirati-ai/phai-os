#!/bin/sh
# /usr/local/bin/cargo on both editions (put there by server/tools/family.sh): Rust's own cargo (/usr/bin/cargo),
# given the crates that came on the disc, so Phai Studio and phs build a new program or site with no network.
# First asks, offline, whether the disc's crates are enough for this project; when they are not (a crate of
# others', another version in its Cargo.lock), cargo runs as it always does and fetches.
#   PHAI_CARGO=plain cargo ...   Rust's own cargo alone
crates=/usr/local/share/phai-crates
real=/usr/bin/cargo
case "${1:-}" in
	build | b | run | r | check | c | test | t | bench | doc | d | clippy | rustc | metadata | tree | generate-lockfile | fetch) ;;
	*) exec $real "$@" ;;
esac
[ "${PHAI_CARGO:-}" != plain ] && [ -d $crates ] || exec $real "$@"
manifest=
prev=
for a in "$@"; do
	[ "$a" = -- ] && break
	[ "$prev" = --manifest-path ] && manifest=$a
	case "$a" in --manifest-path=*) manifest=${a#*=} ;; esac
	prev=$a
done
replace='source.crates-io.replace-with="phai"'
from="source.phai.directory=\"$crates\""
if CARGO_NET_OFFLINE=true $real --config "$replace" --config "$from" metadata --format-version 1 ${manifest:+--manifest-path "$manifest"} > /dev/null 2>&1; then
	CARGO_NET_OFFLINE=true
	export CARGO_NET_OFFLINE
	exec $real --config "$replace" --config "$from" "$@"
fi
exec $real "$@"
