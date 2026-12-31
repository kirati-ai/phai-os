# In the machine: every case of /cases run twice, in a tree unpacked anew each time: by BusyBox (/bb) and by phai-tools (/pt).
# Said the same, ended with the same code, said something on stderr or nothing alike, and left the same tree: ok.
# Different where it is meant to be: the case stands in /accepted with why. An option not known, an operand missing:
# BusyBox ends with 1, ours with 2 (as POSIX leaves free): counted apart.
export LC_ALL=C.UTF-8 TZ=UTC0
sh /tree.sh /w/T || exit 1
cd /w; tar cf /w/tree.tar -C /w T; umask 022
START=$(date +%s)
snap() {
	/bb/find . -exec /bb/stat -c '%N|%F|%a|%u:%g|%h|%s|%t,%T|%Y' {} + 2>/dev/null | /bb/awk -F'|' -v s="$START" 'BEGIN{OFS="|"} { if ($2=="directory") { $6=""; $5="" } if ($8+0>=s-2) $8="now"; print }' | /bb/sort
	/bb/find . -type f -exec /bb/md5sum {} + 2>/dev/null | /bb/sort -k2
}
one() { # SIDE SCRIPT
	# what a case mounted and left is off first
	while /bb/grep -q ' /w/T/' /proc/self/mounts; do /bb/umount -l "$(/bb/awk '$2 ~ "^/w/T/" { gsub(/\\040/, " ", $2); l = $2 } END { print l }' /proc/self/mounts)" || break; done; /bb/rm -f /etc/fstab
	/bb/chmod -R u+rwX /w/T 2>/dev/null; /bb/rm -rf /w/T; /bb/tar xf /w/tree.tar -C /w
	/bb/ln -sfn /$1 /t
	[ -c /dev/null ] || { /bb/rm -f /dev/null; /bb/mknod -m 666 /dev/null c 1 3; }
	( cd /w/T && PATH=/$1 /bb/timeout 20 /bin/sh -c "$2" ) < /dev/null > /w/$1.out 2> /w/$1.err; echo "code $?" > /w/$1.rc
	( cd /w/T && snap ) > /w/$1.tree
	[ -s /w/$1.err ] && echo "stderr: something" >> /w/$1.rc
}
show() { /bb/head -c "${2:-1500}" "$1" | /bb/sed 's/^/      /' | /bb/cat -v; echo; }
one bb :
/bb/cp /w/bb.tree /w/first.tree
n=0 ok=0 bad=0 known=0 asked=0
while IFS='	' read -r name script; do
	case $name in ''|'#'*) continue ;; esac
	n=$((n + 1))
	if [ "$OBSERVE" = 1 ]; then
		one ${WHO:=bb} "$script"
		echo "CASE $name: $script"; echo "   $(/bb/tr '\n' ' ' < /w/$WHO.rc)"; show /w/$WHO.out; show /w/$WHO.err 300; /bb/diff -U0 /w/first.tree /w/$WHO.tree 2>/dev/null | /bb/grep '^[-+][^-+]'
		continue
	fi
	one bb "$script"; one pt "$script"
	d=
	/bb/cmp -s /w/bb.out /w/pt.out || d="$d out"
	/bb/cmp -s /w/bb.rc /w/pt.rc || d="$d code"
	/bb/cmp -s /w/bb.tree /w/pt.tree || d="$d tree"
	if [ -z "$d" ]; then ok=$((ok + 1)); continue; fi
	if [ "$d" = " code" ] && /bb/grep -q "^code 1 *$" /w/bb.rc && /bb/grep -q "^code 2 *$" /w/pt.rc && /bb/grep -q -- "--help')" /w/pt.err; then asked=$((asked + 1)); continue; fi
	why=$(/bb/awk -F'	' -v n="$name" '$1 == n { print $2; exit }' /accepted 2>/dev/null)
	if [ -n "$why" ]; then known=$((known + 1)); w=KNOWN; else bad=$((bad + 1)); w=DIFF; fi
	if [ $w = KNOWN ] && [ -z "$TELL" ]; then echo "KNOWN	$name	$d	$why"; continue; fi
	echo "$w	$name	$d	$script"
	case $d in *out*) /bb/diff -U0 /w/bb.out /w/pt.out | /bb/tail -n +3 | /bb/head -n 14 | /bb/cat -v ;; esac
	case $d in *code*) echo "   bb: $(/bb/tr '\n' ' ' < /w/bb.rc) $(/bb/head -n 2 /w/bb.err)"; echo "   pt: $(/bb/tr '\n' ' ' < /w/pt.rc) $(/bb/head -n 2 /w/pt.err)" ;; esac
	case $d in *tree*) /bb/diff -U0 /w/bb.tree /w/pt.tree | /bb/tail -n +3 | /bb/grep '^[-+]' | /bb/head -n 8 | /bb/cat -v ;; esac
done < /cases
echo "SIDE total=$n same=$ok known=$known usage=$asked different=$bad"
