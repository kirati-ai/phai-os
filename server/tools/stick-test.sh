#!/bin/sh
# phai-stick (docs/phai-usb.md) on a real Linux kernel: Phai Server in QEMU with a USB stick, a USB hard disk and a stick too
# small on it; every disk but the stick refused, Phai's image written, and then a machine started from what was written.
#
#   sh server/tools/stick-test.sh DISK.qcow2 IMAGE.iso       (Git Bash)
#
# DISK: an installed Phai Server that takes ~/.ssh/alpine-phai_ed25519; it is never written (a new layer over it is). The
# image goes in as a disk of its own, read-only. Ports 2291 (SSH) and 4551, 4571. A few minutes; no window.
set -eu
cd "$(dirname "$0")/../.."
base=$1 iso=$2 out=$PWD/server/out/stick-test Q=${QEMU_DIR:-/c/Program Files/qemu}
win() { cygpath -m "$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"; }
fails=0
pass() { echo "  ok    $1"; }
fail() { echo "  FAIL  $1"; fails=$((fails + 1)); }
has() { if echo "$1" | grep -q -- "$2"; then pass "$3"; else fail "$3: $(echo "$1" | tail -2)"; fi; }
on() { ssh -n -i ~/.ssh/alpine-phai_ed25519 -p 2291 -o ConnectTimeout=5 -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR root@127.0.0.1 "$@"; }
mkdir -p "$out"
rm -f "$out"/*.img "$out"/*.qcow2 "$out"/*.fd "$out"/*.log
cargo build --offline --release -p phai-stick --target x86_64-unknown-linux-musl
t=$(cargo test --offline --no-run -p phai-stick --lib --target x86_64-unknown-linux-musl 2>&1 | sed -n 's/.*(\(.*\)).*/\1/p' | tail -1 | tr '\\' /)
"$Q/qemu-img.exe" create -q -f qcow2 -b "$(win "$base")" -F qcow2 "$(cygpath -m "$out")/disk.qcow2"
for f in stick:4G hard:4G small:512M; do truncate -s "${f#*:}" "$out/${f%:*}.img"; done
cp "${base%.qcow2}-uefi-vars.fd" "$out/disk-uefi-vars.fd" 2>/dev/null || true
o=$(cygpath -m "$out")
usb() { echo "-drive if=none,id=$1,format=raw,file=$o/$1.img -device usb-storage,id=u$1,drive=$1,bus=x.0,removable=$2,serial=$3"; }
QEMU_DISK="$out/disk.qcow2" QEMU_SSH=2291 QEMU_WEB= QEMU_MONITOR=4551 QEMU_DISPLAY=none \
	QEMU_EXTRA="-device qemu-xhci,id=x $(usb stick on GOOD1) $(usb hard off HARD1) $(usb small on SMALL1) -drive if=none,id=iso,format=raw,readonly=on,file=$(win "$iso") -device virtio-blk-pci,drive=iso" \
	sh server/tools/qemu-vm.sh > "$out/qemu.log" 2>&1 &
vm=$!
trap 'on poweroff 2>/dev/null || true; kill $vm 2>/dev/null || true' EXIT
i=0; until on true 2>/dev/null; do i=$((i + 1)); [ $i -lt 40 ] || { echo "stick-test: the Server does not answer"; exit 1; }; sleep 3; done
for f in target/x86_64-unknown-linux-musl/release/phai-stick "$t"; do
	scp -q -P 2291 -i ~/.ssh/alpine-phai_ed25519 -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR "$f" root@127.0.0.1:/root/
done
on "cd /root; mv $(basename "$t") tests; chmod +x phai-stick tests"
has "$(on './tests 2>&1' || true)" "test result: ok" "the crate's own tests on Linux"
list=$(on './phai-stick list'); echo "$list"
at() { echo "$list" | sed -n "s/^\([^ ]*\) .*serial $1 .*/\1/p"; }
good=$(at GOOD1) hard=$(at HARD1) small=$(at SMALL1)
img=/dev/$(on 'for d in /sys/block/vd*; do [ "$(cat $d/ro)" = 1 ] && basename $d; done')
size=$(stat -c %s "$iso"); on "[ \$((\$(cat /sys/block/${img#/dev/}/size) * 512)) = $size ]" && pass "the image is there as $img"
write() { on "./phai-stick write $img --to $1 --erase $2 ${3:-} 2>&1" || true; }
own=$(on "sed -n 's#^/dev/\([a-z]*\)[0-9]* / .*#/dev/\1#p' /proc/mounts" | head -1)
has "$(write "${own:-/dev/sda}" none)" "not written" "the machine's own disk is refused"
has "$(write "$hard" HARD1)" "a hard disk, not a stick" "a USB hard disk is refused"
has "$(write "$small" SMALL1)" "the stick holds 512 MiB" "a stick too small is refused"
has "$(write "$good" OTHER)" "not the one that was chosen" "another stick's serial is refused"
has "$(write "$good" GOOD1 "--sha256 $(printf '0%.0s' $(seq 64))")" "damaged" "an image with another SHA-256 is refused"
on "mkfs.vfat $good >/dev/null 2>&1; mkdir -p /media/usb1 && mount -t vfat $good /media/usb1 && echo mine > /media/usb1/mine.txt && (sleep 600 < /media/usb1/mine.txt > /dev/null 2>&1 &)" || fail "the stick could not be mounted for the next two"
has "$(write "$good" GOOD1)" "a program is using" "a stick with an open file is refused"
has "$(on 'cat /media/usb1/mine.txt 2>&1')" mine "its file is still there"
on "pkill -f 'sleep 600'" || true
sum=$(sha256sum < "$iso" | cut -c1-64)
start=$(date +%s)
has "$(write "$good" GOOD1 "--sha256 $sum")" "every byte read back: $sum" "a stick mounted and not in use is taken off, written and read back"
echo "      in $(($(date +%s) - start)) s"
on poweroff 2>/dev/null || true
i=0; while kill -0 $vm 2>/dev/null && [ $i -lt 40 ]; do i=$((i + 1)); sleep 1; done
kill $vm 2>/dev/null || true
if [ "$(head -c "$size" "$out/stick.img" | sha256sum | cut -c1-64)" = "$sum" ]; then pass "seen from outside the machine the stick is the image"; else fail "the stick is not the image"; fi
if [ "$(tr -d '\0' < "$out/hard.img" | head -c 1 | wc -c)$(tr -d '\0' < "$out/small.img" | head -c 1 | wc -c)" = 00 ]; then pass "the other two disks hold nothing still"; else fail "another disk was written"; fi
echo ">>> stick-test: $fails failed; the stick stays at server/out/stick-test/stick.img (start it: desktop/tools/qemu-vm.sh usb FILE)"
[ $fails -eq 0 ]
