#!/bin/sh
# Updates through the website (docs/update-format.md 7 and 8), on a machine installed in QEMU from a TEST disc:
# the list looked at, what is new said, the update brought by a person though the line drops, refused from one who
# is no administrator, installed by `phai-update serve` with a backup first, and one a power cut stopped finished
# at the next start. Windows, Git Bash.
#
#   server/tools/update-web-test.sh server|desktop [--put]
#
# The edition's test disk (qemu-install-test.sh's) is only read: the machine runs on a layer of its own over it, in
# a new folder out/update-web-TIME-PID. This script removes nothing; the folder is yours to delete afterwards.
# --put: the disk is of a disc from before the updater; its programs and service are put there first.
set -eu

edition=${1:?server or desktop}
put=${2:-}
tools=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$tools/../.." && pwd)
QEMU_EDITION=$edition
. "$root/desktop/tools/qemu-edition.sh"
base="$root/$edition/out/qemu-disk.qcow2"
work="$root/$edition/out/update-web-$(date +%m%d-%H%M%S)-$$"
case "$edition" in
	server) sshp=2271 monp=4521 webp=8071 site=8097 ;;
	*) sshp=2272 monp=4522 webp='' site=8098 ;;
esac
KEY="$HOME/.ssh/alpine-phai_ed25519"
O="-o ConnectTimeout=5 -o BatchMode=yes -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR"
on() { ssh -i "$KEY" -p $sshp $O root@127.0.0.1 "$@"; }
SIGN="${USERPROFILE:-$HOME}/.phai/update-dev.key"
tool="$root/target/debug/phai-update"
bin="$root/target/x86_64-unknown-linux-musl/release"
PY=${PYTHON:-python}
fails=0
pass() { echo "PASS  $edition: $*"; }
fail() { echo "FAIL  $edition: $*"; fails=$((fails + 1)); }
has() { if echo "$1" | grep -q -- "$2"; then pass "$3"; else fail "$3: $1"; fi; }
same() { if [ "$1" = "$2" ]; then pass "$3"; else fail "$3: $1, not $2"; fi; }
sha() { cut -c1-64; }

vm=
sitepid=
boot() {
	QEMU_EDITION=$edition QEMU_DISK="$work/disk.qcow2" QEMU_SSH=$sshp QEMU_MONITOR=$monp QEMU_WEB=$webp \
		sh "$root/desktop/tools/qemu-vm.sh" >> "$work/qemu.log" 2>&1 &
	vm=$!
	t=0
	until on true < /dev/null 2> /dev/null; do
		t=$((t + 1))
		kill -0 $vm 2> /dev/null && [ $t -lt 120 ] || { fail "the machine does not answer"; tail -n 5 "$work/qemu.log"; exit 1; }
		sleep 1
	done
}
# QEMU's own `quit`: the power gone, nothing written out
cut_power() {
	"$PY" - $monp <<'P' || true
import socket, sys
s = socket.create_connection(("127.0.0.1", int(sys.argv[1])), 5)
s.settimeout(5)
s.sendall(b"quit\n")
try:
    while s.recv(4096):
        pass
except OSError:
    pass
P
	wait $vm 2> /dev/null || true
	vm=
}
off() { on poweroff < /dev/null > /dev/null 2>&1 || true; wait $vm 2> /dev/null || true; vm=; }
bye() {
	[ -z "$sitepid" ] || kill $sitepid 2> /dev/null || true
	[ -z "$vm" ] || cut_power 2> /dev/null || true
}
trap bye EXIT

mkdir -p "$work/site"
"$Q/qemu-img.exe" create -q -f qcow2 -F qcow2 -b "$(win "$base")" "$(win "$work/disk.qcow2")"
[ ! -f "${base%.qcow2}-uefi-vars.fd" ] || cp "${base%.qcow2}-uefi-vars.fd" "$work/disk-uefi-vars.fd"
boot
release=$(on 'cat /etc/phai-release')
now=$(echo "$release" | sed -n 's/^VERSION_ID=//p' | tr -d '"')
echo "      $edition $now in $work"

if [ "$put" = --put ]; then
	tar -C "$root/$edition/iso/overlay" -cf - etc/init.d/phai-update etc/phai/services/phai-update |
		on 'tar -C / -xf - && chown root:root /etc/init.d/phai-update /etc/phai/services/phai-update && chmod 755 /etc/init.d/phai-update'
	more=
	[ "$edition" = desktop ] || more=phaid
	for p in phai-update phai-center $more; do
		on "cat > /usr/local/bin/$p.new && chmod 755 /usr/local/bin/$p.new && mv /usr/local/bin/$p.new /usr/local/bin/$p" < "$bin/$p"
	done
	on 'rc-update add phai-update default > /dev/null; sync'
	off
	boot
fi
s=$(on 'i=0; until [ -S /run/phai-update.sock ] || [ $i = 30 ]; do i=$((i+1)); sleep 1; done; ls /run/phai-update.sock; pidof phai-update | wc -w' 2>&1)
has "$s" "^1$" "one updater runs from the start"

# ---- the updates: two versions, 12 MB that do not squeeze, each saying what is new
last=${now##*.}
v() { echo "${now%.*}.$((last + $1))"; }
make() { # VERSION FILE KEY NAME: NAME is its own new folder of files
	mkdir -p "$work/$4/etc" "$work/$4/usr/share/phai"
	echo "$release" | sed "s/$now/$1/g" > "$work/$4/etc/phai-release"
	head -c 12000000 /dev/urandom > "$work/$4/usr/share/phai/update-try"
	printf 'th ลองอัปเดต %s | รายละเอียดของรุ่น\nen A try of %s\n' "$1" "$1" > "$work/$4.txt"
	"$tool" make --key "$3" --product "$edition" --version "$1" --from "$now" --news "$work/$4.txt" --out "$2" "$work/$4" > /dev/null
}
one="phai-update-$edition-$(v 1).phu"
two="phai-update-$edition-$(v 2).phu"
"$tool" keygen "$work/other.key" > /dev/null
make "$(v 1)" "$work/site/$one" "$SIGN" files1
make "$(v 1)" "$work/forged.phu" "$work/other.key" files-forged
make "$(v 2)" "$work/$two" "$SIGN" files2
"$tool" list --key "$SIGN" --out "$work/site/releases.phl" "$work/site/$one" > /dev/null
"$PY" "$tools/update-site.py" "$(win "$work/site")" $site > "$work/site.log" 2>&1 &
sitepid=$!

# ---- Phai's own site, asked by TLS: it has updates, or says it has none
s=$(on 'phai-update look 2>&1; true' < /dev/null | head -n 1)
has "$s" "no updates there\|bytes, from\|is the newest" "phai-os.monrak.net answers ($s)"

on "printf 'url = http://10.0.2.2:$site/updates/\n' > /etc/phai/update.conf"
person=$(on "awk -F: '\$1 == \"wheel\" { n = split(\$4, m, \",\"); for (i = 1; i <= n; i++) if (m[i] != \"root\") { print m[i]; exit } }' /etc/group")
on 'id nobodyadmin > /dev/null 2>&1 || adduser -D nobodyadmin'
cache="/home/$person/.cache/phai-update"
s=$(on "su $person -c 'phai-update look' 2>&1; true")
has "$s" "$(v 1) (this machine: $now)" "$person sees the new version"
has "$s" "A try of $(v 1)" "and what is new in it"
s=$(on "su $person -c 'phai-update fetch $cache' 2>&1 | tail -n 1")
has "$s" "/$one\$" "the update comes to the person's own folder"
has "$(cat "$work/site.log")" "^CUT" "though the line dropped in the middle"
same "$(on "sha256sum < $cache/$one" | sha)" "$(sha256sum < "$work/site/$one" | sha)" "byte for byte"

backups() { on 'ls /var/backups/phai 2> /dev/null | grep -c pre-update || true'; }
version() { on 'sed -n s/^VERSION_ID=//p /etc/phai-release' | tr -d '"'; }
b0=$(backups)
on 'cat > /tmp/forged.phu' < "$work/forged.phu"
on "cp $cache/$one /tmp/good.phu; chmod 644 /tmp/good.phu /tmp/forged.phu"
s=$(on "su nobodyadmin -c 'phai-update send /tmp/good.phu' 2>&1; true")
has "$s" "administrators" "one who is no administrator is refused"
s=$(on "su $person -c 'phai-update send /tmp/forged.phu' 2>&1; true")
has "$s" "not trusted" "an update by another key is refused"
same "$(version) $(backups)" "$now $b0" "after the refusals nothing has changed"

p0=$(on 'pidof phai-update')
start=$(date +%s)
s=$(on "su $person -c 'phai-update send $cache/$one' 2>&1; true")
has "$s" "updated to $(v 1)" "$person installs it"
echo "      $(echo "$s" | tr '\n' ' ')in $(($(date +%s) - start)) s"
s=$(on "i=0; until p=\$(pidof phai-update) && [ \"\$p\" != '$p0' ] && [ -S /run/phai-update.sock ] || [ \$i = 30 ]; do i=\$((i+1)); sleep 1; done; pidof phai-update")
if [ -n "$s" ] && [ "$s" != "$p0" ] && [ "$(echo "$s" | wc -w)" -eq 1 ]; then pass "the updater started again, one of it"; else fail "updater pids: $p0, then $s"; fi
same "$(version)" "$(v 1)" "the machine says the new version"
if [ "$(backups)" -gt "$b0" ]; then pass "a backup was made first"; else fail "no backup"; fi
same "$(on 'sha256sum < /usr/share/phai/update-try' | sha)" "$(sha256sum < "$work/files1/usr/share/phai/update-try" | sha)" "the new file is whole"
has "$(on "su $person -c 'phai-update look' 2>&1; true")" "is the newest" "nothing newer is offered after it"

# ---- a power cut between the renames, and the next start
on 'cat > /root/two.phu' < "$work/$two"
on 'phai-update apply /root/two.phu --stop-after 1; sync' > /dev/null 2>&1 || true
has "$(on 'cat /var/lib/phai/update/state')" "applying" "stopped between two files"
cut_power
boot
s=$(on 'i=0; until grep -q ^done /var/lib/phai/update/state || [ $i = 60 ]; do i=$((i+1)); sleep 1; done; cat /var/lib/phai/update/state')
has "$s" "^done $(v 2)" "the update a power cut stopped is finished at the next start"
same "$(version)" "$(v 2)" "and the machine says so"
same "$(on 'sha256sum < /usr/share/phai/update-try' | sha)" "$(sha256sum < "$work/files2/usr/share/phai/update-try" | sha)" "its file whole"
off
echo ">>> $edition: $fails failed"
[ $fails -eq 0 ]
