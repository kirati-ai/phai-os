#!/bin/sh
# Phai's numbers (crates/phai-libm) beside musl's in a machine of Linux: every function of f32 and f64. Results: target/phai-libm/*.txt
#   sh tools/libm-try.sh [EVERY [N]]   every EVERY-th f32 (default 97; the exact ones 8 times as close), N numbers of f64 (default 8000000)
set -e
cd "$(dirname "$0")/.."
D=target/phai-libm; mkdir -p $D; root="$(cygpath -m "$PWD" 2>/dev/null || pwd)"
R="rustc -A warnings -O --edition 2021 --target x86_64-unknown-linux-musl"
$R --crate-name phai_libm --crate-type rlib crates/phai-libm/src/lib.rs -o $D/libphai_libm.rlib
$R -C linker=rust-lld --extern phai_libm=$D/libphai_libm.rlib crates/phai-libm/tests/linux/beside.rs -o $D/beside
go() { # name, what beside is told
  printf 'case "$(uname -s)" in Linux*) ;; *) exit 1;; esac\n/bin/beside %s\n' "$2" > $D/$1.sh
  TAG=libm-$1 T="${SECONDS_EACH:-100}" sh crates/phai-tools/tests/side/linux.sh run $D/$1.sh bin/beside=$root/$D/beside@0755 > $D/$1.txt 2>&1 || true
}
go f32 "f32 ${1:-97}" & go f64 "f64 ${2:-8000000}" & wait
go truth "truth sinh cosh tanh exp exp2 expm1 log log2 log10 log1p pow asinh acosh atanh"; python crates/phai-libm/tests/truth.py $D/truth.txt > $D/nearer.txt
go speed speed # alone, so that it is a measure
for x in f32 f64 nearer speed; do echo "######## $x"; cat $D/$x.txt; done
