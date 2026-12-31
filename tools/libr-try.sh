#!/bin/sh
# Phai's libr and unwinder beside musl and LLVM's: every trial program linked both ways, in a machine of Linux (and of Phai Kernel, when
# PHAI= names its .exe by a Windows path). What the lines should say: docs/results/libc-2026-12-30/README.md
#   sh tools/libr-try.sh             same, heap, life and names, side by side
#   sh tools/libr-try.sh million     a million threads (minutes: SECONDS_EACH=560)
#   sh tools/libr-try.sh speed       the speed of malloc, one machine at a time
set -e
cd "$(dirname "$0")/.."
D=target/phai-libr/try; T=x86_64-unknown-linux-musl; G=crates/phai-libr/tests/linux; mkdir -p $D; rm -f "${D:?}"/*.txt
root="$(cygpath -m "$PWD" 2>/dev/null || pwd)"
sh tools/libr.sh
files=""; for z in Asia_Bangkok America_New_York Europe_London; do files="$files usr/share/zoneinfo/$z=$root/crates/phai-sys/tests/tz/$z"; done
for x in same heap forks names million floors; do
  src=$G/$x.rs; [ $x = floors ] && src=crates/phai-unwind/tests/linux/floors.rs
  rustc -A warnings -O --edition 2021 --target $T -C linker=rust-lld $src -o $D/$x-musl &
  rustc -A warnings -O --edition 2021 --target $T $(sh tools/libr.sh flags) -C link-arg=-Map=$D/$x.map $src -o $D/$x-phai &
  files="$files bin/$x-musl=$root/$D/$x-musl@0755 bin/$x-phai=$root/$D/$x-phai@0755"
done
wait
for x in same heap forks names million floors; do
  [ -f $D/$x-phai ] || { echo "$x was not linked" >&2; exit 1; }
  if grep -q self-contained $D/$x.map; then echo "$x: something of musl or LLVM is in it" >&2; exit 1; fi
done
go() { # script, kernel's name, kernel
  TAG="libr-$1-$2" PHAI="$3" T="${SECONDS_EACH:-200}" sh crates/phai-tools/tests/side/linux.sh run $G/guest/$1.sh $files > $D/$1-$2.log 2>&1 || true
  grep -av "^\[\|^mount:\|^clock:\|^keyb\|^pointer\|^sda\|^power\|^reboot\|^=END\|^acpi\|^stopped" $D/$1-$2.log > $D/$1-$2.txt
}
if [ "$1" = speed ]; then
  go speed linux ""; [ -z "$PHAI" ] || go speed phai-kernel "$PHAI"
else
  for s in ${1:-same heap life names}; do go $s linux "" & [ -z "$PHAI" ] || go $s phai-kernel "$PHAI" & done
  wait
fi
for f in $D/*-linux.txt $D/*-phai-kernel.txt; do if [ -f "$f" ]; then echo "######## $(basename $f .txt)"; cat $f; fi; done
