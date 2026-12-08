#!/bin/sh
# phai-smb with a real client: Linux's own SMB client (the kernel's cifs, written apart from
# Phai's code) mounts Phai Server's shares and uses them as a person would; every right is
# checked both ways. The Server is a VM reached by SSH as root (the Desktop test CD in QEMU, made
# a Server: VARIANT_ID=server, as server/HANDOFF.md says); the client is the same VM over
# 127.0.0.1, or a second VM on the office network (QEMU's socket network) with the Server at
# $SRV (10.9.0.1 by default). Build first:
#
#   cargo build --offline --release --target x86_64-unknown-linux-musl -p phaid -p phai -p phai-smb
#   cargo build --offline --release --target x86_64-unknown-linux-musl -p phai-smb --example notify
#   sh server/tools/smb-test.sh [SERVER-SSH-PORT [CLIENT-SSH-PORT]]     (2227; no client: one VM)
#
# The people's password is made on the Server from /dev/urandom and goes to the client VM over
# SSH, never shown. In two-VM mode the client makes a key of its own for this test, to look at
# the Server's disk. Ends with 1 when anything failed.
set -eu
sport=${1:-2227}
cport=${2:-}
here=$(cd "$(dirname "$0")/../.." && pwd)
R="$here/target/x86_64-unknown-linux-musl/release"
key="$HOME/.ssh/alpine-phai_ed25519"
o="-i $key -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR"
# shellcheck disable=SC2086
S() { ssh $o -p "$sport" root@127.0.0.1 "$@"; }
# shellcheck disable=SC2086
C() { ssh $o -p "${cport:-$sport}" root@127.0.0.1 "$@"; }
# shellcheck disable=SC2086
scp -q $o -P "$sport" "$R/phaid" "$R/phai" "$R/phai-smb" root@127.0.0.1:/root/

# the Server: phaid with the directory, two people, three shares, phai-smb
S sh -s << 'SERVER'
set -u
for f in phaid phai phai-smb; do chmod 755 /root/$f; mv /root/$f /usr/local/bin/$f; done
grep -q VARIANT_ID=server /etc/phai-release || echo VARIANT_ID=server >> /etc/phai-release
kill $(pidof phai-smb) 2> /dev/null
# Phai Server's own phaid runs under phai-init (PID 1) or OpenRC (each would start its own again);
# the test CD of the Desktop has none
if [ "$(cat /proc/1/comm)" = phai-init ] && phai-init status 2> /dev/null | grep -q phaid; then
	phai-init restart phaid > /dev/null 2>&1
elif [ -x /etc/init.d/phaid ] && rc-service phaid status > /dev/null 2>&1; then
	rc-service phaid restart > /dev/null 2>&1
else
	kill $(pidof phaid) 2> /dev/null; sleep 1
	setsid /usr/local/bin/phaid --http none > /var/log/phaid.log 2>&1 < /dev/null &
fi
sleep 2
umask 077
[ -s /root/smb-pw ] || head -c 12 /dev/urandom | od -An -tx1 | tr -d ' \n' > /root/smb-pw
for p in somchai mana; do phai dir add-person login=$p display=$p password=- < /root/smb-pw > /dev/null 2>&1; done
for s in docs sales boss; do phai dir add-share name=$s display=$s > /dev/null 2>&1; done
phai dir grant share=docs who=somchai level=read-write > /dev/null
phai dir grant share=sales who=somchai level=read > /dev/null
phai dir grant share=boss who=mana level=read-write > /dev/null
umask 022
D=/srv/share/docs
rm -rf "${D:?}"/* /srv/share/sales/* /srv/share/boss/*
printf 'สวัสดี\n' > "$D/สรุปงาน.txt"; printf 'c\n' > "$D/Readme.txt"; mkdir -p "$D/ปี 2569"; printf 'x\n' > "$D/ปี 2569/รายงาน.txt"
mkdir "$D/ลับ"; printf 's\n' > "$D/ลับ/a.txt"; chmod 700 "$D/ลับ"
mkdir "$D/ดูได้"; printf 'k\n' > "$D/ดูได้/เก็บ.txt"; chgrp office "$D/ดูได้" "$D/ดูได้/เก็บ.txt"; chmod 750 "$D/ดูได้"; chmod 660 "$D/ดูได้/เก็บ.txt"
printf 'r\n' > "$D/อ่านอย่างเดียว.txt"; chmod 640 "$D/อ่านอย่างเดียว.txt"
printf 'งบประมาณ\n' > "$D/งบ.txt"; chown somchai "$D/งบ.txt"
mkdir "$D/มาก"; i=0; while [ $i -lt 3000 ]; do : > "$D/มาก/ไฟล์ $i.txt"; i=$((i + 1)); done; chown -R somchai "$D/มาก"
printf 'p\n' > /srv/share/sales/ราคา.txt
for p in somchai mana; do printf '%s:%s\n' $p "$(phai-smb --hash < /root/smb-pw)"; done > /etc/phai/smb-users
chmod 600 /etc/phai/smb-users
setsid /usr/local/bin/phai-smb > /var/log/phai-smb.log 2>&1 < /dev/null &
sleep 1
SERVER

# the client's side of CHANGE_NOTIFY (crates/phai-smb/examples/notify.rs)
# shellcheck disable=SC2086
scp -q $o -P "${cport:-$sport}" "$R/examples/notify" root@127.0.0.1:/root/notify

if [ -n "$cport" ]; then
	# the client VM: the password, and a key of its own to look at the Server's disk
	S cat /root/smb-pw | C 'umask 077; cat > /root/smb-pw'
	C 'umask 077; [ -f /root/.ssh/smbtest ] || ssh-keygen -q -t ed25519 -N "" -f /root/.ssh/smbtest; cat /root/.ssh/smbtest.pub' | S 'umask 077; k=$(cat); grep -qF "$k" /root/.ssh/authorized_keys || echo "$k" >> /root/.ssh/authorized_keys'
	srv=${SRV:-10.9.0.1}
	there="ssh -n -i /root/.ssh/smbtest -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR root@$srv"
else
	srv=127.0.0.1
	there="sh -c"
fi

# the client: every check; `on` runs a command on the Server's own disk
C "SRV=$srv THERE='$there' sh -s" << 'CLIENT'
set -u
fails=0
ok() { echo "PASS $*"; }
bad() { echo "FAIL $*"; fails=$((fails + 1)); }
# yes/no WHAT COMMAND...: the command must work / must be refused
yes() { w=$1; shift; if "$@" > /tmp/smb-out 2>&1; then ok "$w"; else bad "$w: $(tail -1 /tmp/smb-out)"; fi; }
# a refusal is the Server's answer: no answer (the port closed, a firewall, a timeout) fails the
# check (seen 2026-12-08: Phai Server's firewall dropped 445 and every refused mount passed;
# /mnt/x is made first, so a mount is never refused for want of its folder)
noanswer='Operation in progress|Connection refused|Connection timed out|No route to host|Host is unreachable|Network is unreachable'
no() { w=$1; shift; if "$@" > /tmp/smb-out 2>&1; then bad "$w: allowed"; elif tail -1 /tmp/smb-out | grep -Eq "$noanswer"; then bad "$w: no answer ($(tail -1 /tmp/smb-out | sed 's/.*: //'))"; else ok "$w (refused: $(tail -1 /tmp/smb-out | sed 's/.*: //'))"; fi; }
# `on CMD`: a command on the Server's own disk (a file, so `sh -c` sees it too; /tmp may not run programs)
printf '#!/bin/sh
exec %s "$*"
' "$THERE" > /root/on; chmod 755 /root/on; PATH=/root:$PATH; export PATH
modprobe cifs
mkdir -p /mnt/x
mnt() { mkdir -p "$3"; mount -t cifs "//$SRV/$2" "$3" -o "username=$1,password=$(cat /root/smb-pw),vers=${4:-3.1.1},noperm,actimeo=0${5:-}"; }
off() { umount "$@" 2> /dev/null; true; }
off /mnt/docs /mnt/docs2 /mnt/sales /mnt/boss
echo "client: $(hostname), the Server at $SRV"

for v in 3.1.1 3.0 2.1; do
	yes "somchai mounts docs on SMB $v" mnt somchai docs /mnt/docs $v
	off /mnt/docs
done
no "a wrong password" mount -t cifs "//$SRV/docs" /mnt/x -o username=somchai,password=wrong,noperm
no "somebody unknown" mount -t cifs "//$SRV/docs" /mnt/x -o username=nobody,password=wrong,noperm
no "somchai mounts boss (no right)" mnt somchai boss /mnt/boss
no "mana mounts docs (no right)" mnt mana docs /mnt/docs2
yes "mana mounts boss" mnt mana boss /mnt/boss
yes "mana writes in boss" sh -c 'echo m > /mnt/boss/ของมานะ.txt && [ "$(on stat -c %U /srv/share/boss/ของมานะ.txt)" = mana ]'
off /mnt/boss

mnt somchai docs /mnt/docs; mnt somchai sales /mnt/sales
cd /mnt/docs
yes "a Thai name read" sh -c '[ "$(cat สรุปงาน.txt)" = สวัสดี ]'
yes "a file in a Thai folder" sh -c '[ "$(cat "ปี 2569/รายงาน.txt")" = x ]'
yes "a name in other letter case found" sh -c '[ "$(cat /mnt/docs/README.TXT)" = c ]'
head -c 25165824 /dev/urandom > /root/big
sum=$(sha256sum < /root/big)
yes "24 MB written, the same bytes there" sh -c "cp /root/big big.bin && [ \"\$(on 'sha256sum < /srv/share/docs/big.bin')\" = '$sum' ]"
yes "24 MB read back the same" sh -c "[ \"\$(sha256sum < big.bin)\" = '$sum' ]"
yes "a new file is the person's" sh -c '[ "$(on stat -c %U /srv/share/docs/big.bin)" = somchai ]'
yes "cut to 100 bytes" sh -c 'truncate -s 100 big.bin && [ "$(on stat -c %s /srv/share/docs/big.bin)" = 100 ]'
yes "made a folder, moved a file in, renamed" sh -c 'mkdir งาน && echo n > ใหม่.txt && mv ใหม่.txt งาน/ย้าย.txt && on test -f /srv/share/docs/งาน/ย้าย.txt'
no "a folder that is not empty removed" rmdir งาน
yes "a file and its folder removed" sh -c 'rm งาน/ย้าย.txt big.bin && rmdir งาน && ! on test -e /srv/share/docs/งาน'
yes "3000 files listed" sh -c '[ "$(ls มาก | wc -l)" = 3000 ]'
yes "a time set on another's file the person may write" sh -c 'touch -d "2020-01-02 03:04:05" สรุปงาน.txt && [ "$(on stat -c %Y /srv/share/docs/สรุปงาน.txt)" = "$(date -d "2020-01-02 03:04:05" +%s)" ]'
yes "a time set on a folder the person may write" sh -c 'touch -d "2021-03-04 05:06:07" "ปี 2569"'
no "a time on a file the person may not write" touch -d "2020-01-02 03:04:05" อ่านอย่างเดียว.txt
no "writing a file the person may only read" sh -c 'echo x >> อ่านอย่างเดียว.txt'
# phai-smb refuses the listing (STATUS_ACCESS_DENIED); Linux's client has already put . and ..
# in it and shows it empty, so what is checked is that nothing in it is seen
no "a folder closed to the person: none of its names seen" sh -c 'ls -a ลับ | grep -q a.txt'
no "reading a file in it" cat ลับ/a.txt
no "removing it" rm -r ลับ
yes "it is still there" on test -f /srv/share/docs/ลับ/a.txt
yes "a folder the person may read: listed" sh -c '[ "$(ls ดูได้)" = เก็บ.txt ]'
yes "a file there written (the file allows it)" sh -c 'echo w >> ดูได้/เก็บ.txt'
no "but not removed (the folder does not)" rm ดูได้/เก็บ.txt
no "nor renamed" mv ดูได้/เก็บ.txt ดูได้/x.txt
no "nor moved out" mv ดูได้/เก็บ.txt ออก.txt
yes "the read share read" sh -c '[ "$(cat /mnt/sales/ราคา.txt)" = p ]'
no "the read share: a new file" sh -c 'echo z > /mnt/sales/new.txt'
no "the read share: removing" rm /mnt/sales/ราคา.txt
no "the read share: a folder" mkdir /mnt/sales/d
no "the read share: a time" touch /mnt/sales/ราคา.txt
yes "free space told" sh -c "df /mnt/docs | grep -q //$SRV/docs"

# locks: a second connection of its own (nosharesock), read without the client's cache
mnt somchai docs /mnt/docs2 3.1.1 ,nosharesock,cache=none
flock -x /mnt/docs/งบ.txt -c 'touch /tmp/held; sleep 6' &
t=0; while [ ! -f /tmp/held ] && [ $t -lt 50 ]; do sleep 0.1; t=$((t + 1)); done
no "a file locked by one connection: the other may not lock it" flock -n -x /mnt/docs2/งบ.txt true
no "nor read it" cat /mnt/docs2/งบ.txt
no "nor write it" sh -c 'echo x >> /mnt/docs2/งบ.txt'
wait
rm -f /tmp/held
yes "let go: the other locks it" flock -n -x /mnt/docs2/งบ.txt true
yes "and reads it" sh -c '[ "$(cat /mnt/docs2/งบ.txt)" = งบประมาณ ]'
flock -s /mnt/docs/งบ.txt -c 'touch /tmp/held; sleep 4' &
t=0; while [ ! -f /tmp/held ] && [ $t -lt 50 ]; do sleep 0.1; t=$((t + 1)); done
yes "a shared lock: another shared one with it" flock -n -s /mnt/docs2/งบ.txt true
no "but not an exclusive one" flock -n -x /mnt/docs2/งบ.txt true
wait
rm -f /tmp/held
cd /
off /mnt/docs /mnt/docs2 /mnt/sales

# CHANGE_NOTIFY: `notify` waits on a folder of the share (cifs asks the Server to tell it) while a
# name is made or removed there, on the Server's own disk or through another mount; at most 5 s
chmod 755 /root/notify
notified() {
	rm -f /tmp/notify-out
	# shellcheck disable=SC2086
	/root/notify ${TREE:-} "$1" > /tmp/notify-out 2>&1 &
	np=$!
	sleep 1
	sh -c "$2"
	t=0; while kill -0 $np 2> /dev/null && [ $t -lt 50 ]; do sleep 0.1; t=$((t + 1)); done
	kill $np 2> /dev/null
	grep -q "$3" /tmp/notify-out || { cat /tmp/notify-out; false; }
}
mnt somchai docs /mnt/docs; mnt somchai docs /mnt/docs2 3.1.1 ,nosharesock
yes "a name made on the Server's disk: told to the client watching" notified /mnt/docs "on 'touch /srv/share/docs/จากเซิร์ฟเวอร์.txt'" "action 1: จากเซิร์ฟเวอร์.txt"
yes "a name made through another connection: told" notified /mnt/docs "echo x > /mnt/docs2/จากอีกเครื่อง.txt" "action 1: จากอีกเครื่อง.txt"
yes "a name removed: told" notified /mnt/docs "rm /mnt/docs2/จากอีกเครื่อง.txt /mnt/docs2/จากเซิร์ฟเวอร์.txt" "action 2: "
yes "a folder made in a Thai folder: told" notified "/mnt/docs/ปี 2569" "mkdir '/mnt/docs2/ปี 2569/ไตรมาส 1'" "action 1: ไตรมาส 1"
TREE=--tree
yes "the whole tree watched (WATCH_TREE): a file two folders down told by its path" notified /mnt/docs "echo x > '/mnt/docs2/ปี 2569/ไตรมาส 1/งบ.txt'" "action 1: ปี 2569.ไตรมาส 1.งบ.txt"
yes "and a folder made down there: told" notified /mnt/docs "mkdir '/mnt/docs2/ปี 2569/ไตรมาส 1/ใหม่'" "action 1: ปี 2569.ไตรมาส 1.ใหม่"
TREE=
rm -r '/mnt/docs2/ปี 2569/ไตรมาส 1'
off /mnt/docs /mnt/docs2
yes "sealed (3.1.1): mounted to be told" mnt somchai docs /mnt/docs 3.1.1 ,seal
yes "sealed: a name made, told" notified /mnt/docs "on 'touch /srv/share/docs/ลับ-ใหม่.txt; rm /srv/share/docs/ลับ-ใหม่.txt'" "action 1: ลับ-ใหม่.txt"
off /mnt/docs

# encryption (ส5): asked by the client (seal), then required by the server (--encrypt)
for v in 3.1.1 3.0; do
	yes "sealed on SMB $v: mounted" mnt somchai docs /mnt/docs $v ,seal
	yes "sealed on SMB $v: 24 MB written and read back the same" sh -c "cp /root/big /mnt/docs/sealed.bin && [ \"\$(on 'sha256sum < /srv/share/docs/sealed.bin')\" = '$sum' ] && [ \"\$(sha256sum < /mnt/docs/sealed.bin)\" = '$sum' ] && rm /mnt/docs/sealed.bin"
	off /mnt/docs
done
on 'kill $(pidof phai-smb); sleep 1; setsid /usr/local/bin/phai-smb --encrypt > /var/log/phai-smb.log 2>&1 < /dev/null & sleep 1'
yes "the server encrypting every session: 3.1.1 mounts unasked" mnt somchai docs /mnt/docs 3.1.1
yes "and its messages are sealed" sh -c '[ "$(cat /mnt/docs/สรุปงาน.txt)" = สวัสดี ] && on "grep -q \"somchai signed in .*, sealed\" /var/log/phai-smb.log"'
off /mnt/docs
no "a 2.1 client refused (it cannot seal)" mnt somchai docs /mnt/docs 2.1
on 'kill $(pidof phai-smb); sleep 1; setsid /usr/local/bin/phai-smb > /var/log/phai-smb.log 2>&1 < /dev/null & sleep 1'
yes "phai-smb still running" on pidof phai-smb
echo "phai-smb's log:"; on tail -3 /var/log/phai-smb.log
rm -f /root/big /tmp/smb-out
echo "$fails failed"
[ $fails = 0 ]
CLIENT
