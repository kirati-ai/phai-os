# In the machine: what a table of small cases does not show. PASS or FAIL a line. /pt ours, /pts ours built to be stopped
# at a step (cargo feature test-steps), /bb BusyBox to look with.
export LC_ALL=C.UTF-8 TZ=UTC0 PATH=/bb
n=0 bad=0
ok() { n=$((n + 1)); if [ "$2" = "$3" ]; then echo "PASS	$1"; else bad=$((bad + 1)); echo "FAIL	$1: '$2', not '$3'"; fi; }
sum() { ( cd "$1" 2>/dev/null || exit; find . ! -type d -exec stat -c '%n %F %a %u:%g %s %Y' {} + | sort; find . -type d -exec stat -c '%n %a %u:%g' {} + | sort; find . -type f -exec md5sum {} + | sort -k2 ) | md5sum; }
now() { cut -d' ' -f1 /proc/uptime; }
mkdir -p /d1 /d2 /small; N=${N:-200000}
# Phai Kernel promises all memory file systems together a quarter of the memory, and takes no nr_inodes=
mount -t tmpfs -o size=256k small /small
for d in d1 d2; do mount -t tmpfs -o size=700m,nr_inodes=1000000 $d /$d 2>/dev/null || {
	[ $N = 20000 ] || { N=20000; umount /tmp; mount -t tmpfs -o size=10m,mode=1777 tmp /tmp; }; mount -t tmpfs -o size=100m $d /$d; }; done
for d in d1 d2 small; do mountpoint -q /$d || { echo "HARD: no disk of its own at /$d: nothing tried"; exit 1; }; done

echo "# mv between two disks, stopped at each step: the old is whole or the new is, and what is there is never half"
tree() { rm -rf /d1/src /d2/* /d2/.phai*; mkdir -p /d1/src/a/b; for i in 1 2 3; do head -c 20000 /dev/urandom > /d1/src/a/f$i; done; echo x > /d1/src/a/b/x; ln -s f1 /d1/src/a/l; ln /d1/src/a/f1 /d1/src/hard; mkfifo /d1/src/pipe; chmod 4711 /d1/src/a/f2; chown 7:8 /d1/src/a/f3; touch -d '2020-01-02 03:04:05' /d1/src/a/f1; }
step=0 lost=0 oldw=0 neww=0 both=0
while :; do
	step=$((step + 1)); tree; want=$(sum /d1/src)
	PHAI_TOOLS_STOP=$step /pts/mv /d1/src /d2/dst 2> /w.err; c=$?
	[ $c = 137 ] || break
	o=$(sum /d1/src) d=$(sum /d2/dst)
	[ "$o" = "$want" ] && oldw=$((oldw + 1)); [ "$d" = "$want" ] && neww=$((neww + 1)); [ "$o" = "$want" ] && [ "$d" = "$want" ] && both=$((both + 1))
	if [ "$o" != "$want" ] && [ "$d" != "$want" ]; then lost=$((lost + 1)); echo "   lost: $(cat /w.err)"; fi
	# a target that is there is whole always
	[ -e /d2/dst ] && [ "$d" != "$want" ] && { lost=$((lost + 1)); echo "   half: $(cat /w.err)"; }
done
echo "   $((step - 1)) steps: old whole $oldw, new whole $neww, both $both"
ok "a tree moved, stopped at each step" "$lost,$c,$(sum /d2/dst),$([ $step -gt 20 ] && echo steps)" "0,0,$want,steps"
ok "nothing left where it was" "$(ls -A /d1)$(ls -A /d2)" dst
for how in "mv" "cp"; do
	step=0 lost=0
	while :; do
		step=$((step + 1)); rm -rf /d1/* /d2/* /d2/.phai*; head -c 50000 /dev/urandom > /d1/new; head -c 30000 /dev/urandom > /d2/old
		a=$(md5sum < /d1/new) b=$(md5sum < /d2/old)
		PHAI_TOOLS_STOP=$step /pts/$how /d1/new /d2/old 2> /w.err; c=$?
		[ $c = 137 ] || break
		t=$(md5sum < /d2/old); s=$(md5sum < /d1/new 2>/dev/null)
		[ "$t" = "$a" ] || [ "$t" = "$b" ] || { lost=$((lost + 1)); echo "   half: $(cat /w.err)"; }
		[ "$s" = "$a" ] || [ "$t" = "$a" ] || { lost=$((lost + 1)); echo "   lost: $(cat /w.err)"; }
	done
	echo "   $((step - 1)) steps"
	ok "$how a file over another, stopped at each step" "$lost,$c,$(md5sum < /d2/old)" "0,0,$a"
done
export PATH=/pt:/bb
rm -rf /d1/* /d2/* /d2/.phai*

echo "# a tree 5,000 deep (10,000 bytes of path)"
t=$(now); seg=$(awk 'BEGIN { for (i = 0; i < 99; i++) s = s "d/"; print s }')
# from the bottom up, so no path is long: what is made so far goes into a hundred new folders above it
mkdir /d1/d; echo bottom > /d1/d/f; i=0
while [ $i -lt 50 ]; do mkdir -p /d1/x/$seg; mv /d1/d /d1/x/$seg/d; mv /d1/x /d1/d; i=$((i + 1)); done; mv /d1/d /d1/deep
/pt/cp -a /d1/deep /d1/deep2; ok "cp -a" $? 0
/pt/chmod -R u+rwx,go-rwx /d1/deep2; ok "chmod -R" $? 0
/pt/chown -R 7:8 /d1/deep2; ok "chown -R" $? 0
ok "ls -R" "$(/pt/ls -R /d1/deep2 | grep -c '^d$')" 5000
/pt/mv /d1/deep2 /d2/deep2; ok "mv to another disk" $? 0
ok "moved whole" "$(/pt/ls -R /d2/deep2 | grep -c '^d$\|^f$') $(ls /d1)" "5001 deep"
/pt/rm -r /d1/deep /d2/deep2; ok "rm -r" "$?$(ls -A /d1 /d2 | tr -d '\n')" "0/d1:/d2:"
echo "   $(now) from $t"

echo "# $N names in one folder"
mkdir /d1/many; t=$(now); ( cd /d1/many; seq 1 $N | sed 's/^/n/' | xargs /pt/touch ); ok "touch" "$(/pt/ls /d1/many | wc -l)" $N
t2=$(now); /pt/ls -l /d1/many > /dev/null; ok "ls -l" $? 0; t3=$(now)
/pt/cp -a /d1/many /d1/many2; ok "cp -a" "$?$(/pt/ls /d1/many2 | wc -l)" 0$N; t4=$(now)
/pt/rm -r /d1/many; ok "rm -r" "$?$(ls /d1)" 0many2; t5=$(now)
/pt/mv /d1/many2 /d2/many2; ok "mv to another disk" "$?$(/pt/ls /d2/many2 | wc -l)$(ls /d1)" 0$N; t6=$(now); /bb/rm -r /d2/many2; t7=$(now)
echo "   seconds up: touch $t-$t2, ls -l -$t3, cp -a -$t4, rm -$t5, mv -$t6, BusyBox's rm -$t7"

echo "# holes"
truncate -s 1G /d1/hole; echo end >> /d1/hole; printf mid | dd of=/d1/hole bs=1 seek=500000000 conv=notrunc 2>/dev/null
/pt/cp /d1/hole /d1/hole2; ok "a file of 1 GiB with holes copied" "$? $(cmp /d1/hole /d1/hole2 && echo same) $(stat -c %s /d1/hole2)" "0 same 1073741828"
b=$(stat -c %b /d1/hole2); ok "its copy takes no more room (blocks $b)" "$([ "$b" -le 64 ] && echo yes)" yes
/pt/mv /d1/hole2 /d2/h; ok "moved to another disk, holes too" "$?$(cmp /d1/hole /d2/h)$([ "$(stat -c %b /d2/h)" -le 64 ] && echo yes)" 0yes
truncate -s 1M /d1/allhole; /pt/cp /d1/allhole /d1/ah2; ok "nothing but a hole" "$(stat -c '%s %b' /d1/ah2)" "1048576 0"
rm -f /d1/* /d2/*

echo "# files that grow while they are read"
( i=0; while [ $i -lt 3000 ]; do echo "line $i"; i=$((i + 1)); done >> /d1/log ) & w=$!
/bb/timeout 20 /pt/cp /d1/log /d1/log2; ok "cp of a growing file ends" $? 0
wait $w; l=$(stat -c %s /d1/log2); ok "and is the beginning of it" "$(head -c $l /d1/log | cmp - /d1/log2 && echo yes)" yes
/bb/timeout 5 /pt/cat /d1/log2 >> /d1/log2; ok "cat f >> f" "$? $(stat -c %s /d1/log2)" "1 $l"
: > /d1/g; /bb/timeout 6 /pt/tail -s 0.2 -f /d1/g > /d1/seen & w=$!
i=0; while [ $i -lt 50 ]; do echo "l$i" >> /d1/g; i=$((i + 1)); sleep 0.02; done; sleep 1
: > /d1/g; sleep 0.5; echo after >> /d1/g; sleep 0.6; wait $w
ok "tail -f: every line, and after it was cut" "$(wc -l < /d1/seen) $(tail -n 1 /d1/seen)" "51 after"
echo one > /d1/t; /bb/timeout 4 /pt/tail -s 0.2 -F /d1/t > /d1/seen 2>/dev/null & w=$!
sleep 0.5; echo two >> /d1/t; mv /d1/t /d1/t.1; echo last >> /d1/t.1; sleep 0.5; echo new > /d1/t; wait $w
ok "tail -F: a log turned over" "$(tr '\n' ' ' < /d1/seen)" "one two last new "
rm -f /d1/*

echo "# a pipe nobody reads, a disk that is full, an input that is not there"
set -o pipefail
yes | head -c 3000000 > /d1/y
/pt/cat /d1/y | head -n 1 > /dev/null; ok "cat into a closed pipe: ended by the signal, no word" $? 141
mkdir /d1/wide; (cd /d1/wide && seq 1 4000 | sed 's/^/a-name-long-enough-/' | xargs touch) # more than a pipe holds, or ls may end first
/pt/ls -l /d1/wide 2>/dev/null | head -n 1 > /dev/null; c=$?; ok "ls into a closed pipe" "$([ $c = 141 ] || [ $c = 1 ] && echo yes)" yes
set +o pipefail
rm -rf /d1/wide
/pt/cat /d1/y > /small/f 2> /w.err; ok "cat to a full disk: 1 and why" "$? $(cat /w.err)" "1 cat: cannot write: No space left on device"
rm -f /small/*; echo old > /small/keep
/pt/cp /d1/y /small/keep 2> /w.err; ok "cp over a file on a full disk: the old is whole" "$? $(cat /small/keep) $(ls -A /small)" "1 old keep"
/pt/cp /d1/y /small/new 2> /dev/null; ok "cp to a full disk: no half of it" "$? $(ls -A /small)" "1 keep"
/pt/mv /d1/y /small/keep 2> /w.err; ok "mv to a full disk: nothing moved" "$? $(stat -c %s /d1/y) $(cat /small/keep) $(ls -A /small)" "1 3000000 old keep"
mkdir -p /d1/big/x; cp /d1/y /d1/big/x/; /pt/mv /d1/big /small/ 2> /dev/null; ok "a tree to a full disk: nothing moved" "$? $(ls -A /small) $(ls /d1/big/x)" "1 keep y"
rm /small/keep; : > /small/out; cat /dev/zero > /small/fill 2>/dev/null; /pt/ls -l / > /small/out 2> /w.err; ok "ls to a full disk" "$?" 1
rm -rf /small/* /d1/*
/pt/cat <&- > /dev/null 2>/w.err; ok "stdin shut: nothing to read" "$?" 0

echo "# rights, owners, ACLs, devices"
umask 077; echo x > /d1/p; chmod 666 /d1/p; /pt/cp /d1/p /d1/q; ok "cp heeds the umask" "$(stat -c %a /d1/q)" 600; umask 022
/pt/mkdir -m 700 /d1/priv; ok "mkdir -m" "$(stat -c %a /d1/priv)" 700
mkdir /d1/sg; chown 0:50 /d1/sg; chmod 2775 /d1/sg; /pt/mkdir /d1/sg/in; ok "a folder in a set-group-id one" "$(stat -c '%a %g' /d1/sg/in)" "2755 50"
mknod /d1/zero c 1 5; /pt/cp -a /d1/zero /d1/z2; ok "cp -a of a device" "$(stat -c '%F %t,%T' /d1/z2)" "character special file 1,5"
/pt/cp -r /d1/zero /d1/z3; ok "cp -r of a device" "$(stat -c '%F' /d1/z3)" "character special file"
mkfifo /d1/ff; ( echo through > /d1/ff ) & /pt/cp /d1/ff /d1/got; ok "cp of a FIFO without -r: what comes out" "$(cat /d1/got)" through
echo secret > /d1/s; chown 1000:1000 /d1/s; chmod 4755 /d1/s
su malee -c '/pt/cp -p /d1/s /tmp/s'; ok "cp -p by one who may not give files away: no set-user-id" "$(stat -c '%a %u' /tmp/s)" "755 1001"
su somchai -c '/pt/chmod 777 /d1/p' 2>/dev/null; ok "chmod of another's file refused" "$? $(stat -c %a /d1/p)" "1 666"
su somchai -c '/pt/rm -rf /d1/priv' 2>/dev/null; ok "rm of another's folder refused" "$? $(ls -d /d1/priv)" "1 /d1/priv"
su somchai -c '/pt/cp -r /d1/priv /tmp/pc' 2>/dev/null; ok "cp of a folder one may not read: 1" $? 1
rm -rf /d1/* /tmp/*

echo "# a running program written over; a mount in a tree"
cp /bb/busybox /d1/prog 2>/dev/null || cp /bin/busybox /d1/prog; ln -s prog /d1/sleep; /d1/sleep 3 & w=$!; sleep 0.3
/pt/cp /bin/busybox /d1/prog; ok "cp over a running program" "$?" 0; kill $w
mkdir -p /d1/m/mnt; mount -t tmpfs in /d1/m/mnt; echo k > /d1/m/mnt/k
/pt/rm -r /d1/m 2>/dev/null; ok "rm -r leaves a mount's folder and says so" "$? $(ls /d1/m)" "1 mnt"
umount /d1/m/mnt; mkdir -p /d1/r; mount -o bind / /d1/r 2>/dev/null; [ -d /d1/r/bin ] && { /pt/rm -rf /d1/r 2>/dev/null; ok "rm -rf of the root by a bind mount" "$? $([ -x /bin/busybox ] && echo alive)" "1 alive"; umount /d1/r; }
mkdir -p /d1/w/in; mount -t tmpfs in /d1/w/in; /pt/mv /d1/w /d1/w/in/ 2>/dev/null; ok "mv into itself through a mount" "$? $(ls -A /d1/w/in)" "1 "; umount /d1/w/in
echo "HARD total=$n failed=$bad"
