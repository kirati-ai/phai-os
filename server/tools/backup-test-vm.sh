#!/bin/sh
# Milestone ก4's done-when (docs/blueprint.md section 4), run ON an installed Phai Server by
# server/tools/backup-test.sh: back up, wipe, restore, and every file's sha256 (busybox
# sha256sum, a reference program) matches; a restore makes a backup first; strange backups are
# refused and write nothing; a full destination is said plainly and keeps no half file.
set -u
fails=0
pass() { echo "PASS  $*"; }
fail() { echo "FAIL  $*"; fails=$((fails + 1)); }
note() { echo "      $*"; }
W=/tmp/bt
D=/var/backups/phai
rm -rf "$W" "$D"
mkdir -p "$W"

echo ">>> Making an office's files (Thai names, a user, a link, 50 MB, strange names)"
adduser -D -h /home/rung rung > /dev/null 2>&1 || true
mkdir -p /srv/office/รายงาน /srv/office/ว่าง /home/rung/งาน /srv/strange /var/lib/phai
i=0
while [ $i -lt 200 ]; do
	head -c $((i * 37 + 1)) /dev/urandom > "/srv/office/รายงาน/ไฟล์-$i.txt"
	i=$((i + 1))
done
head -c 50000000 /dev/urandom > /srv/office/big.bin
echo 'สวัสดี บันทึกของรุ่ง' > /home/rung/งาน/โน้ต.txt
chown -R rung:rung /home/rung
chmod 640 /home/rung/งาน/โน้ต.txt
ln -sf รายงาน/ไฟล์-1.txt /srv/office/latest
echo state > /var/lib/phai/state
printf x > "/srv/strange/$(printf 'bad\nname')"
printf x > "/srv/strange/$(printf '\377').txt"

SRC="/etc /root /home /srv /var/lib/phai"
# Every file's sha256 (busybox), and every path's mode, owner, kind (and time for files and folders)
sums() { find $SRC -path /srv/strange -prune -o -type f -print | sort | while IFS= read -r f; do sha256sum "$f"; done; }
meta() {
	find $SRC -path /srv/strange -prune -o -print | sort | while IFS= read -r f; do
		if [ -L "$f" ]; then stat -c '%n %a %u %g link %N' "$f"; else stat -c '%n %a %u %g %F %Y' "$f"; fi
	done
}
sums > $W/before.sums
meta > $W/before.meta
note "$(wc -l < $W/before.sums) files, $(du -sm /etc /root /home /srv /var/lib/phai | awk '{s+=$1} END {print s}') MB under $SRC"

echo ">>> phai backup"
if phai backup > $W/backup.out 2>&1; then pass "phai backup exit 0"; else fail "phai backup: $(cat $W/backup.out)"; fi
sed 's/^/      /' $W/backup.out
B=$(ls $D/phai-backup-*.tar $D/phai-backup-*.tar.sealed 2> /dev/null | head -1)
[ -n "$B" ] && [ "$(stat -c %a "$B")" = 600 ] && pass "the backup $B is mode 600" || fail "no backup file, or not mode 600"
grep -q 'bad\\nname (strange name)' $W/backup.out && grep -q 'strange name' $W/backup.out && [ "$(grep -c 'strange name' $W/backup.out)" = 2 ] &&
	pass "both strange names were refused and listed" || fail "strange names not listed as refused"
ls -A $D | grep -q '^\.' && fail "a hidden part file is left in $D" || pass "no part file left"

echo ">>> The reference: busybox tar reads it, busybox sha256sum agrees with the manifest"
mkdir -p $W/x
if tar tvf "$B" > $W/tv.txt 2>&1 && tar xf "$B" -C $W/x 2> $W/x.err; then pass "busybox tar lists and extracts it ($(wc -l < $W/tv.txt) members)"; else fail "busybox tar: $(cat $W/x.err)"; fi
(cd $W/x && find etc root home srv var/lib/phai -type f -print | sort | while IFS= read -r f; do sha256sum "$f"; done) | sed 's|  |  /|' > $W/tar.sums
cmp -s $W/tar.sums $W/before.sums && pass "every file busybox tar took out has the sha256 of the machine's file" || { fail "tar's files differ"; diff $W/before.sums $W/tar.sums | head; }
grep -v '^end ' $W/x/phai-backup/manifest | awk '{ p=$0; sub(/^[^ ]+ [^ ]+ /, "", p); print $1 "  /" p }' | sort -k2 > $W/manifest.sums
sort -k2 $W/before.sums > $W/before.sorted
cmp -s $W/manifest.sums $W/before.sorted && pass "the manifest's sha256 lines are busybox sha256sum's" || { fail "manifest differs from sha256sum"; diff $W/before.sorted $W/manifest.sums | head; }
rm -rf $W/x
phai restore "$B" --check > $W/check.out 2> /dev/null && pass "phai restore --check: $(head -1 $W/check.out | tr -s ' ')" || fail "check: $(cat $W/check.out)"

echo ">>> Wipe: /srv and /home emptied, the user removed, /etc/motd changed, /var/lib/phai/state gone"
rm -rf /srv/* /home/*
deluser rung > /dev/null 2>&1
echo changed > /etc/motd
rm -f /var/lib/phai/state
id rung > /dev/null 2>&1 && fail "the wipe did not remove rung" || note "rung is gone, /srv is $(ls -A /srv | wc -l) entries"

echo ">>> phai restore"
before_count=$(ls $D/*.tar | wc -l)
if phai restore "$B" > $W/restore.out 2>&1; then pass "phai restore exit 0"; else fail "phai restore: $(cat $W/restore.out)"; fi
sed 's/^/      /' $W/restore.out
P=$(ls $D/*-pre-restore.tar 2> /dev/null | head -1)
[ -n "$P" ] && pass "a backup was made first: $P" || fail "no pre-restore backup"
[ -n "$P" ] && tar xOf "$P" etc/motd 2> /dev/null | grep -q changed && pass "it holds the machine as it was (the changed /etc/motd)" || fail "the pre-restore backup does not hold the changed motd"
sums > $W/after.sums
meta > $W/after.meta
cmp -s $W/after.sums $W/before.sums && pass "sha256 of every file ($(wc -l < $W/after.sums)) matches before the backup" || { fail "sha256 differs after restore"; diff $W/before.sums $W/after.sums | head -20; }
cmp -s $W/after.meta $W/before.meta && pass "mode, owner, kind and time of every path match ($(wc -l < $W/after.meta))" || { fail "metadata differs after restore"; diff $W/before.meta $W/after.meta | head -20; }
id rung > /dev/null 2>&1 && [ "$(stat -c %U /home/rung/งาน/โน้ต.txt)" = rung ] && pass "rung is back and owns their note" || fail "rung not back"
[ "$(readlink /srv/office/latest)" = "รายงาน/ไฟล์-1.txt" ] && pass "the link is a link again" || fail "link not restored"
find / -xdev -name '.phai-restore-*' 2> /dev/null | grep -q . && fail "temporary restore files left" || pass "no temporary restore file left"

echo ">>> Strange backups are refused, nothing written"
count=$(ls $D/*.tar | wc -l)
keys=$(sha256sum /root/.ssh/authorized_keys)
phaid_sum=$(sha256sum /usr/local/bin/phaid)
/usr/local/bin/phai-craft-test $W/bad "$B" | sed 's/^/      /'
for f in dotdot absolute outside through-link control flipped; do
	if phai restore $W/bad/$f.tar > $W/bad-$f.out 2>&1; then
		fail "$f.tar was restored"
	else
		grep -qi 'refused\|damaged\|does not match' $W/bad-$f.out && pass "$f.tar refused: $(tr -s ' ' < $W/bad-$f.out | tail -1 | cut -c1-110)" || fail "$f.tar: $(cat $W/bad-$f.out)"
	fi
done
[ "$(ls $D/*.tar | wc -l)" = "$count" ] && pass "no backup-before was made for any of them" || fail "a backup-before was made for a refused backup"
[ "$(sha256sum /root/.ssh/authorized_keys)" = "$keys" ] && [ "$(sha256sum /usr/local/bin/phaid)" = "$phaid_sum" ] && [ ! -e /srv/l ] &&
	pass "authorized_keys, phaid and /srv untouched" || fail "a refused backup changed something"

echo ">>> A full destination"
mkdir -p /mnt/small
mount -t tmpfs -o size=8m tmpfs /mnt/small
if phai backup --to /mnt/small > $W/full.out 2>&1; then fail "backup into 8 MB succeeded?"; else
	grep -q 'not enough room' $W/full.out && pass "8 MB: $(tail -1 $W/full.out | cut -c1-120)" || fail "8 MB: $(cat $W/full.out)"
fi
[ -z "$(ls -A /mnt/small)" ] && pass "nothing written to /mnt/small" || fail "left in /mnt/small: $(ls -A /mnt/small)"
umount /mnt/small
# Room when checked, filled by something else while writing: a 520 MB ext4 (no reserve), the
# backup needs about 430 MB (400 MB more for this case), and 0.5 s in a filler takes 100 MB.
head -c 400000000 /dev/urandom > /srv/office/big2.bin
truncate -s 520M /var/tmp/small.img
mkfs.ext4 -q -F -m 0 /var/tmp/small.img
mount -o loop /var/tmp/small.img /mnt/small
note "$(df -m /mnt/small | tail -1 | awk '{print $4}') MB free on /mnt/small"
(usleep 500000; dd if=/dev/zero of=/mnt/small/filler bs=1M count=100 2> /dev/null) &
if phai backup --to /mnt/small > $W/full2.out 2>&1; then
	note "the filler came too late; the backup fit ($(tail -1 $W/full2.out))"
else
	pass "filled while writing: $(tail -1 $W/full2.out | cut -c1-120)"
fi
wait
left=$(ls -A /mnt/small | grep -v '^filler$' | grep -v '^lost+found$')
case "$left" in
	'') pass "no half file in /mnt/small" ;;
	phai-backup-*.tar|phai-backup-*.tar.sealed) phai restore "/mnt/small/$left" --check > /dev/null 2>&1 && pass "only a whole backup in /mnt/small" || fail "a broken $left" ;;
	*) fail "left in /mnt/small: $left" ;;
esac
umount /mnt/small
rm -f /var/tmp/small.img /srv/office/big2.bin

echo ">>> While a backup runs: phai status answers, a second backup is told busy"
phai backup > $W/b1.out 2>&1 &
usleep 100000
t0=$(date +%s)
phai status > $W/st.out 2>&1
t1=$(date +%s)
grep -q 'phaid .* running' $W/st.out && pass "phai status answered from phaid in $((t1 - t0)) s" || fail "status: $(cat $W/st.out)"
phai backup > $W/b2.out 2>&1
grep -q busy $W/b2.out && pass "a second backup: $(tail -1 $W/b2.out)" || note "the first backup had finished: $(tail -1 $W/b2.out)"
wait
phai status | grep -i 'phaid\|memory' | sed 's/^/      /'
rm -f /usr/local/bin/phai-craft-test
echo ">>> $fails failed"
exit $fails
