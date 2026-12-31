# The tree every case starts from, made once by BusyBox in $1 and kept as a tar. Its times are all before 2026-12.
umask 022
mkdir -p "$1" && cd "$1" || exit 1
printf 'alpha\nbeta\ngamma\ndelta\nepsilon\n' > a.txt
printf 'one two three\nfour five\n\n\nsix  seven\teight\n' > b.txt
printf '10\n9\n2\n33\n2\n-5\n1.5\n0x1f\nabc\n' > num.txt
printf 'name:age:city\nsomchai:42:chiang mai\nmalee:7:bangkok\nnoage\n:x:\n' > c.csv
printf 'สวัสดี ไผ่\nที่นี่ มี ปู่\nabc กขค\n' > thai.txt
printf 'apple\nApple\nbanana\nbanana\ncherry\napple\n' > dup.txt
printf 'zeta\nalpha\nBeta\n_under\n10\n9\n' > unsorted.txt
printf 'tab\there\n  lead\ntrail  \n' > ws.txt
printf 'dos\r\nline\r\n' > crlf.txt
printf 'no newline at end' > nonl.txt
: > empty.txt
printf 'a\000b\001\002\n\377\376z\n' > bin.dat
printf 'hidden\n' > .hidden
printf '#!/bin/sh\necho ran "$@"\n' > run.sh; chmod 755 run.sh
printf 'secret\n' > priv; chmod 600 priv
printf 'read only\n' > ro.txt; chmod 444 ro.txt
printf 'x' > suid; chmod 4755 suid
printf 'space\n' > 'sp ace'
printf 'dash\n' > ./-dash
printf 'star\n' > 'st*r'
/bb/seq 1 3000 > big.txt
mkdir -p dir/sub/deep empty sticky ro_dir
chmod 1777 sticky
printf 'nested\n' > dir/sub/n.txt
printf 'x file\n' > dir/x.txt
printf 'deep one\n' > dir/sub/deep/z.c
printf 'int main;\n' > dir/main.c
printf 'k = v\n# note\nport=80\n\n[web]\nroot = /srv\n' > dir/conf.ini
chmod 750 dir/sub
printf 'r\n' > ro_dir/f; chmod 555 ro_dir
ln -s a.txt sym
ln -s dir symdir
ln -s nowhere dangling
ln -s ../a.txt dir/up
ln a.txt hard
mkfifo fifo
chown 1000:1000 b.txt; chown 1001:50 dir/x.txt; chown -h 1000:50 sym
/bb/find . -exec /bb/touch -h -d @1700000000 {} +
/bb/touch -d @1600000000 b.txt; /bb/touch -d @1690000000 num.txt; /bb/touch -d @1710000000 thai.txt
/bb/touch -h -d @1650000000 dangling; /bb/touch -d @1000000000 dir/x.txt; /bb/touch -d @1700000001 big.txt
