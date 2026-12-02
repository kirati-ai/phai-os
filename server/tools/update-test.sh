#!/bin/sh
# Milestone ก6 (docs/blueprint.md section 4) on the disk install-test.sh leaves: an update from a
# USB stick with no internet, a file with one bit changed refused, a file signed by another key
# refused, a backup before every update, and a power cut in the middle of an update after which
# the machine boots and the update is finished. Windows, Git Bash, VirtualBox; VM
# Phai-OS-Server-Test. The signing key: %USERPROFILE%\.phai\update-dev.key (docs/update-format.md 3).
#
#   server/tools/update-test.sh
#
# The "USB stick" is a small FAT disk attached to the VM (VirtualBox's USB needs its extension
# pack); the machine sees it as a removable disk and mounts it the same way.
set -eu

server=$(cd "$(dirname "$0")/.." && pwd)
root=$(cd "$server/.." && pwd)
VB="${VBOXMANAGE:-/c/Program Files/Oracle/VirtualBox/VBoxManage.exe}"
VM=Phai-OS-Server-Test
KEY="$HOME/.ssh/alpine-phai_ed25519"
O="-o ConnectTimeout=5 -o BatchMode=yes -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR"
SSH="ssh -i $KEY -p 2224 $O root@127.0.0.1"
SIGN="${USERPROFILE:-$HOME}/.phai/update-dev.key"
win() { cygpath -w "$1" 2> /dev/null || echo "$1"; }
out="$server/out/update-test"
fails=0
pass() { echo "PASS  $*"; }
fail() { echo "FAIL  $*"; fails=$((fails + 1)); }
off() { "$VB" controlvm "$VM" poweroff > /dev/null 2>&1 || true; sleep 2; }
wait_ssh() {
	t=0
	until $SSH true 2> /dev/null; do t=$((t + 1)); [ $t -lt 90 ] || return 1; done
}
[ -f "$SIGN" ] || { echo "update-test: no signing key $SIGN" >&2; exit 1; }

echo ">>> Building phai-update and the programs"
(cd "$root" && cargo build --offline --release -p phai-update > /dev/null 2>&1 && cargo build --offline --release --target x86_64-unknown-linux-musl > /dev/null 2>&1)
tool="$root/target/release/phai-update"
bin="$root/target/x86_64-unknown-linux-musl/release"

echo ">>> Booting the installed disk"
off
"$VB" storageattach "$VM" --storagectl SATA --port 0 --device 0 --type dvddrive --medium emptydrive
"$VB" modifyvm "$VM" --boot1 disk --boot2 none
wait_boot() { "$VB" startvm "$VM" --type headless > /dev/null; wait_ssh; }
# the USB stick: 64 MB, port 2
"$VB" storagectl "$VM" --name SATA --portcount 3 > /dev/null 2>&1 || true
usb="$server/out/update-usb.vdi"
"$VB" storageattach "$VM" --storagectl SATA --port 2 --device 0 --medium none > /dev/null 2>&1 || true
"$VB" closemedium disk "$(win "$usb")" --delete > /dev/null 2>&1 || rm -f "$usb"
"$VB" createmedium disk --filename "$(win "$usb")" --size 64 --format VDI > /dev/null
"$VB" storageattach "$VM" --storagectl SATA --port 2 --device 0 --type hdd --hotpluggable on --medium "$(win "$usb")"
wait_boot || { fail "the disk does not answer"; off; exit 1; }
release=$($SSH 'cat /etc/phai-release')
now=$(echo "$release" | sed -n 's/^VERSION_ID=//p' | tr -d '"')
echo "      installed version: $now"

# Updates: the machine's own files, version +1, +2 and +3 in the last part
make_update() { # VERSION FILE [KEYFILE]
	rm -rf "$out/root"
	mkdir -p "$out/root/usr/local/bin" "$out/root/etc"
	cp "$bin/phai" "$bin/phaid" "$bin/phai-install" "$out/root/usr/local/bin/"
	echo "$release" | sed "s/$now/$1/g" > "$out/root/etc/phai-release"
	"$tool" make --key "${3:-$SIGN}" --product server --version "$1" --from "$now" --out "$2" "$out/root" | sed 's/^/      /'
}
mkdir -p "$out"
base=${now%.*}
last=${now##*.}
v1="$base.$((last + 1))"
v2="$base.$((last + 2))"
v3="$base.$((last + 3))"
make_update "$v1" "$out/phai-update-server-$v1.phu"
make_update "$v2" "$out/phai-update-server-$v2.phu"
make_update "$v3" "$out/phai-update-server-$v3.phu"
# one bit changed in the middle; the same update signed by another key
cp "$out/phai-update-server-$v1.phu" "$out/one-bit.phu"
size=$(wc -c < "$out/one-bit.phu")
mid=$((size / 2))
byte=$(od -An -tu1 -j "$mid" -N1 "$out/one-bit.phu" | tr -d ' ')
printf "$(printf '\\%03o' $((byte ^ 4)))" | dd of="$out/one-bit.phu" bs=1 seek="$mid" conv=notrunc 2> /dev/null
cmp -s "$out/one-bit.phu" "$out/phai-update-server-$v1.phu" && fail "the copy did not change"
openssl rand -hex 32 > "$out/other.key"
make_update "$v1" "$out/other-key.phu" "$out/other.key"

echo ">>> Writing the USB stick (as if on another computer), then no network"
# the 64 MB disk, whatever letter it got
dev=$($SSH 'for d in /sys/block/sd*; do [ "$(cat $d/size)" = 131072 ] && echo /dev/${d##*/}; done' | head -n 1)
echo "      the USB stick is $dev"
$SSH "mkfs.vfat -n PHAI-USB $dev > /dev/null && mkdir -p /mnt/usb && mount $dev /mnt/usb" || fail "the USB stick"
for f in "phai-update-server-$v1.phu" "phai-update-server-$v2.phu" "phai-update-server-$v3.phu" one-bit.phu other-key.phu; do
	scp -P 2224 -i "$KEY" $O "$out/$f" root@127.0.0.1:/mnt/usb/ > /dev/null
done
scp -P 2224 -i "$KEY" $O "$bin/phai-update" root@127.0.0.1:/root/phai-update > /dev/null
$SSH 'chmod +x /root/phai-update; sync; umount /mnt/usb; ip route del default 2> /dev/null; ip route | grep -c default' | grep -q '^0$' && pass "no default route: no internet" || fail "a default route is still there"
$SSH "mount $dev /mnt/usb && ls /mnt/usb" | tr '\n' ' ' | sed 's/^/      USB: /'
echo

backups() { $SSH 'ls /var/backups/phai 2> /dev/null | grep -c pre-update || true'; }
b0=$(backups)
r=$($SSH 'phai update /mnt/usb/one-bit.phu 2>&1; echo "exit $?"' | tr '\n' ' ')
echo "$r" | grep -q "signature refused" && echo "$r" | grep -q "exit 1" && pass "one bit changed: refused ($(echo "$r" | grep -o 'signature refused[^.]*' | head -n 1))" || fail "one bit: $r"
r=$($SSH 'phai update /mnt/usb/other-key.phu 2>&1; echo "exit $?"' | tr '\n' ' ')
echo "$r" | grep -q "is not trusted here" && pass "signed by another key: refused" || fail "other key: $r"
[ "$($SSH 'sed -n s/^VERSION_ID=//p /etc/phai-release')" = "$now" ] && [ "$(backups)" = "$b0" ] && pass "after the refusals: still $now, no backup made, nothing written" || fail "something changed after a refusal"

start=$(date +%s)
pid0=$($SSH 'pidof phaid')
r=$($SSH "phai update /mnt/usb/phai-update-server-$v1.phu 2>&1; echo \"exit \$?\"")
echo "$r" | sed 's/^/      /'
sleep 4
s=$($SSH 'phai status | head -n 1; sed -n s/^VERSION_ID=//p /etc/phai-release; pidof phaid; cat /var/lib/phai/update/state' 2>&1)
echo "$s" | head -n 1 | grep -q "Phai Server $v1" && echo "$s" | grep -q "^done $v1" && pass "updated from the USB stick to $v1 in $(( $(date +%s) - start )) s" || fail "the update: $s"
[ "$(backups)" -gt "$b0" ] && pass "a backup was made first ($(backups) pre-update backups)" || fail "no pre-update backup"
pid1=$(echo "$s" | sed -n 3p)
[ -n "$pid1" ] && [ "$pid1" != "$pid0" ] && pass "phaid started again (pid $pid0 to $pid1)" || fail "phaid pids: $pid0 $pid1"
h=$($SSH 'sha256sum /usr/local/bin/phaid | cut -c1-64')
[ "$h" = "$(sha256sum "$bin/phaid" | cut -c1-64)" ] && pass "the new phaid is the one in the update" || fail "phaid differs"

echo ">>> A power cut between the renames (phai-update apply --stop-after 1, then the power off)"
$SSH "/root/phai-update apply /mnt/usb/phai-update-server-$v2.phu --stop-after 1; sync" | sed 's/^/      /'
"$VB" controlvm "$VM" poweroff > /dev/null 2>&1 || true
sleep 3
if wait_boot; then
	s=$($SSH 'sed -n s/^VERSION_ID=//p /etc/phai-release; cat /var/lib/phai/update/state; grep "finished the update" /var/log/phaid.log | tail -n 1' 2>&1)
	echo "$s" | sed 's/^/      /'
	echo "$s" | head -n 1 | grep -q "^$v2$" && echo "$s" | grep -q "^done $v2" && pass "it booted, and phaid finished the update to $v2 from the journal" || fail "after the cut: $s"
else
	fail "the machine did not boot after the power cut"
fi

echo ">>> A power cut 1 s into phai update (in the backup or the staging)"
$SSH "mount $dev /mnt/usb 2> /dev/null; ip route del default 2> /dev/null; true"
$SSH "phai update /mnt/usb/phai-update-server-$v3.phu > /dev/null 2>&1 &" || true
sleep 1
"$VB" controlvm "$VM" poweroff > /dev/null 2>&1 || true
sleep 3
if wait_boot; then
	s=$($SSH 'sed -n s/^VERSION_ID=//p /etc/phai-release; cat /var/lib/phai/update/state; rc-status --crashed | wc -l; sha256sum /usr/local/bin/phai /usr/local/bin/phaid | cut -c1-64' 2>&1)
	v=$(echo "$s" | head -n 1)
	good=$(sha256sum "$bin/phai" "$bin/phaid" | cut -c1-64 | tr '\n' ' ')
	whole=$(echo "$s" | tail -n 2 | tr '\n' ' ')
	case "$v" in "$v2" | "$v3") pass "it booted with a whole version: $v" ;; *) fail "version after the cut: $v" ;; esac
	[ "$whole" = "$good" ] && pass "phai and phaid are whole files" || fail "files after the cut: $whole"
	echo "$s" | sed -n 3p | grep -q '^0$' && pass "no crashed service" || fail "a service crashed"
else
	fail "the machine did not boot after the second power cut"
fi

$SSH 'umount /mnt/usb 2> /dev/null; poweroff' > /dev/null 2>&1 || true
sleep 5
off
"$VB" storageattach "$VM" --storagectl SATA --port 2 --device 0 --medium none > /dev/null 2>&1 || true
echo ">>> $fails failed"
[ $fails -eq 0 ]
