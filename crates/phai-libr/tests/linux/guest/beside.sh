# Two builds of phai asked the same on a machine that runs phaid: beside.sh OLD NEW. Changes nothing there; prints no answer, only whether they agree.
case "$(uname -s)" in Linux*) ;; *) exit 1;; esac
mkdir -p /tmp/pt; O=$1; N=$2; bad=0; n=0
clean() { sed "s#$1#phai#g; s/[0-9][0-9]*/N/g" $2; }
while read -r a; do
  $O $a > /tmp/pt/o 2>&1; ro=$?; $N $a > /tmp/pt/n 2>&1; rn=$?; n=$((n+1))
  clean "$O" /tmp/pt/o > /tmp/pt/o1; clean "$N" /tmp/pt/n > /tmp/pt/n1
  if [ $ro = $rn ] && cmp -s /tmp/pt/o1 /tmp/pt/n1; then echo "same  rc $rn, $(wc -l < /tmp/pt/n) lines: $a"; else bad=$((bad+1)); echo "DIFFERENT rc $ro $rn: $a, $(diff /tmp/pt/o1 /tmp/pt/n1 | grep -c '^[+-][^+-]') lines"; fi
done <<L

--help
--version
status
status --th
status --json
status --clean
qr ไผ่
issue 24 80
dir
office
versions
versions --json
ask status
ask nothing
nonsense
find
find --json
update /nope --check
restore /nope --check
L
echo "asked $n, different $bad"
i=0; f=0; b=$(date +%s); while [ $i -lt 300 ]; do $N status > /dev/null 2>&1 || f=$((f+1)); i=$((i+1)); done; echo "300 times: failed $f, $(( $(date +%s) - b )) s"
i=0; b=$(date +%s); while [ $i -lt 300 ]; do $O status > /dev/null 2>&1; i=$((i+1)); done; echo "the one before: $(( $(date +%s) - b )) s"
rm -rf /tmp/pt
