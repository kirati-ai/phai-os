#!/bin/sh
# Phai's own libc and unwinder as the two archives a Rust program for Linux is linked with, in musl's and LLVM's place
# (docs/libc-plan.md). Out: target/phai-libr/NAME/{libunwind.a,libc.a}
#   sh tools/libr.sh            both
#   sh tools/libr.sh unwind     the unwinder alone (musl's libc beside it)
# A program with them:  RUSTFLAGS="$(sh tools/libr.sh flags)" cargo build --release --target x86_64-unknown-linux-musl -p NAME
set -e
cd "$(dirname "$0")/.."
T=x86_64-unknown-linux-musl
root="$(rustc --print sysroot)"
B="$root/lib/rustlib/$(rustc -vV | sed -n 's/^host: //p')/bin"
one() { # crate, archive's name, folder
  out="target/phai-libr/$3"; mkdir -p "$out"
  rustc --edition 2021 --crate-name "$(echo "$1" | tr - _)" --crate-type rlib --emit "obj=$out/$2.o" --target $T \
    --cfg phai_exports -C panic=abort -C codegen-units=1 -C opt-level=2 -C relocation-model=pic -C force-unwind-tables=yes "crates/$1/src/lib.rs"
  # nothing of core's own: a panic there would come back here, and a program has only those of core's functions it uses itself
  if "$B/llvm-nm" -u "$out/$2.o" | grep "4core"; then echo "$1: asks for these of core's; a panic, or a function that is not inlined" >&2; exit 1; fi
}
pack() { # archive, folder, objects: whole or not at all, a build may be reading it
  (cd "target/phai-libr/$2"; a=$1; shift 2; rm -f "new-$a"; "$B/llvm-ar" rcs "new-$a" "$@"; mv -f "new-$a" "$a")
}
case "${1:-all}" in
  unwind) one phai-unwind unwind unwind; pack libunwind.a unwind unwind.o ;;
  all)
    one phai-unwind unwind all & u=$!; one phai-libm m all & m=$!; one phai-libr c all; wait $u; wait $m
    pack libunwind.a all unwind.o; pack libc.a all c.o m.o # Rust's std asks for one archive, as musl's is one
    ;;
  flags) echo "-C linker=rust-lld -C link-self-contained=no -L native=$(cygpath -m "$PWD" 2>/dev/null || pwd)/target/phai-libr/all" ;;
esac
