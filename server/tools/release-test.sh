#!/bin/sh
# Milestone ก7's parts that a VM can show, on the disk install-test.sh leaves (docs/blueprint.md
# section 4): the nightly backup and its 7 nights, the thanks page, a clean system (decision 40),
# the idle memory. The real mini PCs and the 7 days are the owner's. Windows, Git Bash.
#
#   server/tools/release-test.sh
set -eu

server=$(cd "$(dirname "$0")/.." && pwd)
VB="${VBOXMANAGE:-/c/Program Files/Oracle/VirtualBox/VBoxManage.exe}"
VM=Phai-OS-Server-Test
KEY="$HOME/.ssh/alpine-phai_ed25519"
O="-o ConnectTimeout=5 -o BatchMode=yes -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR"
SSH="ssh -i $KEY -p 2224 $O root@127.0.0.1"
fails=0
pass() { echo "PASS  $*"; }
fail() { echo "FAIL  $*"; fails=$((fails + 1)); }
off() { "$VB" controlvm "$VM" poweroff > /dev/null 2>&1 || true; sleep 2; }

off
"$VB" storageattach "$VM" --storagectl SATA --port 0 --device 0 --type dvddrive --medium emptydrive
"$VB" modifyvm "$VM" --boot1 disk --boot2 none
"$VB" startvm "$VM" --type headless > /dev/null
t=0
until $SSH true 2> /dev/null; do t=$((t + 1)); [ $t -lt 90 ] || { fail "no SSH"; off; exit 1; }; done
until $SSH '[ $(cut -d. -f1 /proc/uptime) -ge 60 ]' 2> /dev/null; do sleep 3; done

c=$($SSH 'grep -c "periodic/daily" /etc/crontabs/root; [ -x /etc/periodic/daily/phai-backup ] && echo runs; phai-cron status | grep -c "run-parts /etc/periodic/daily"' 2>&1 | tr '\n' ' ')
[ "$c" = "1 runs 1 " ] && pass "phai-cron runs /etc/periodic/daily every night, with phai-backup in it" || fail "cron: $c"
# nine nights in a row, a second apart (the names carry the time)
$SSH 'rm -f /var/backups/phai/*-nightly*.tar /var/backups/phai/*-nightly*.tar.sealed; for i in 1 2 3 4 5 6 7 8 9; do /etc/periodic/daily/phai-backup; sleep 1; done'
n=$($SSH 'ls /var/backups/phai | grep -c -- -nightly' 2>&1)
first=$($SSH 'ls /var/backups/phai | grep -- -nightly | head -n 1' 2>&1)
[ "$n" = 7 ] && pass "nine nightly backups made, the last 7 kept" || fail "$n nightly backups kept"
$SSH 'tail -n 3 /var/log/phai-nightly.log' | sed 's/^/      /'
echo "      oldest kept: $first"

h=$(curl -s -D - -o "$server/out/thanks.html" "http://127.0.0.1:8082/phai/thanks" | tr -d '\r' | head -n 1)
pk=$(grep -o 'ในเครื่องนี้ [0-9]* ชิ้น ในนั้น [0-9]* ชิ้น' "$server/out/thanks.html" || true)
[ "$h" = "HTTP/1.1 200 OK" ] && [ -n "$pk" ] && pass "the thanks page: $pk use GPL" || fail "thanks page: $h"
apk=$($SSH 'apk list --installed 2> /dev/null | wc -l')
echo "$pk" | grep -q "ในเครื่องนี้ $apk ชิ้น" && pass "it lists every installed package ($apk)" || fail "the page does not list $apk packages"

clean=$($SSH 'for p in apache2 php83 mariadb nginx; do apk info -e $p; done; ls /var/www 2> /dev/null; pidof php-fpm85; true' 2>&1)
[ -z "$clean" ] && pass "a clean server: no Apache, MariaDB or nginx, PHP not running (decision 50: PHP-FPM only for a PHP site, ว3)" || fail "not clean: $clean"

m=$($SSH 'awk "/^MemTotal/ {t=\$2} /^MemFree/ {f=\$2} /^Buffers/ {b=\$2} /^Cached/ {c=\$2} /^SReclaimable/ {r=\$2} /^Shmem:/ {s=\$2} END {print int((t-f-b-c-r+s)/1024)}" /proc/meminfo' 2>&1)
echo "      idle memory on the VM: $m MiB (decision 39: 100 MiB is measured on a real mini PC)"
$SSH poweroff > /dev/null 2>&1 || true
sleep 5
off
echo ">>> $fails failed"
[ $fails -eq 0 ]
