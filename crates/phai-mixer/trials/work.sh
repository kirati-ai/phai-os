# What a machine still gets done beside programs that only run: pipes, programs started, pipelines. Run as late.sh is.
now() { cut -d' ' -f1 /proc/uptime; }
t() { a=$(now); sh -c "$2" >/dev/null 2>&1; b=$(now); echo "$1: $(echo "$a $b" | awk '{printf "%.2f", $2-$1}') s"; }
all() {
t "pipe 1 GB by 64 KB" "/bb/dd if=/dev/zero bs=65536 count=16384 | /bb/cat > /dev/null"
t "pipe 20 MB by 512" "/bb/dd if=/dev/zero bs=512 count=40000 | /bb/cat > /dev/null"
t "1000 programs" 'i=0; while [ $i -lt 1000 ]; do /bb/true; i=$((i+1)); done'
t "300 pipelines" 'i=0; while [ $i -lt 300 ]; do echo a | /bb/cat | /bb/wc -c; i=$((i+1)); done'
}
for r in 1 2 3; do echo "== alone $r"; all; done
for i in 1 2 3 4 5 6 7 8; do /bin/late burn 140 >/dev/null 2>&1 & done
for r in 1 2 3; do echo "== beside 8 that run $r"; all; done
