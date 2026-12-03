#!/bin/sh
# Phai Server, left running for days with knocks on purpose (milestone ก7's "7 days", on a VM while
# there is no mini PC; the owner, 2026-12-02: "อะไรที่ เป็น server ได้ ก็จัดมา"). On the disk that
# install-test.sh leaves (VM Phai-OS-Server-Test). Windows, Git Bash, run in the background.
#
#   server/tools/soak-test.sh [days]      (default 7; run it again to go on after a stop)
#
# Every 10 minutes: memory in use, load, phaid's answer and how long it took, crashed services,
# disk use, kernel errors -> server/out/soak/samples.csv. Every 6 hours, one knock in turn:
#   cut   the power cut off (VBoxManage poweroff), then started: back up and answering, no ext4 error
#   kill  phaid killed (-9): supervise-daemon brings it back within 5 s
#   full  the disk filled to the last byte: phaid still answers, a backup fails with a message and
#         leaves nothing broken; the file removed afterwards
#   reboot a clean reboot from phai's own command path (rc-service), back and answering
# Each night crond's backup is counted (7 kept). server/out/soak/summary.txt is written every hour.
# An uptime that falls with no cut or reboot knock is written "FAIL UNPLANNED REBOOT". The kernel's
# console goes to a serial port logged to server/out/soak/console-*.log (a new file each time the
# VM is started), so the text of a panic is kept.
set -u

server=$(cd "$(dirname "$0")/.." && pwd)
VB="${VBOXMANAGE:-/c/Program Files/Oracle/VirtualBox/VBoxManage.exe}"
VM=Phai-OS-Server-Test
KEY="$HOME/.ssh/alpine-phai_ed25519"
O="-o ConnectTimeout=5 -o BatchMode=yes -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR"
SSH="ssh -i $KEY -p 2224 $O root@127.0.0.1"
days=${1:-7}
dir="$server/out/soak"
mkdir -p "$dir"
csv="$dir/samples.csv"
events="$dir/events.log"
state="$dir/started"

now() { date +%s; }
win() { cygpath -w "$1" 2> /dev/null || echo "$1"; }
stamp() { date '+%Y-%m-%d %H:%M:%S'; }
log() { echo "$(stamp)  $*" | tee -a "$events"; }

[ -s "$state" ] || now > "$state"
started=$(cat "$state")
end=$((started + days * 86400))
[ -s "$csv" ] || echo "time,uptime_s,mem_used_mib,load1,phaid_ok,phaid_ms,crashed,disk_pct,kernel_errors,nightly_backups" > "$csv"

# Up and answering within `secs`; 0 when it is
wait_up() {
	secs=$1
	t0=$(now)
	while [ $(($(now) - t0)) -lt "$secs" ]; do
		$SSH 'phai status > /dev/null 2>&1' 2> /dev/null && return 0
		sleep 3
	done
	return 1
}

boot() {
	if ! "$VB" list runningvms | grep -q "\"$VM\""; then
		"$VB" storageattach "$VM" --storagectl SATA --port 0 --device 0 --type dvddrive --medium emptydrive > /dev/null 2>&1
		"$VB" modifyvm "$VM" --boot1 disk --boot2 none > /dev/null 2>&1
		# the kernel's console on COM1, into a file of this start's own
		"$VB" modifyvm "$VM" --uart1 0x3F8 4 --uartmode1 file "$(win "$dir/console-$(date +%m%d-%H%M).log")" > /dev/null 2>&1
		"$VB" startvm "$VM" --type headless > /dev/null
	fi
	wait_up 600
}

sample() {
	line=$($SSH '
		up=$(cut -d. -f1 /proc/uptime)
		mem=$(awk "/^MemTotal/ {t=\$2} /^MemFree/ {f=\$2} /^Buffers/ {b=\$2} /^Cached/ {c=\$2} /^SReclaimable/ {r=\$2} /^Shmem:/ {s=\$2} END {print int((t-f-b-c-r+s)/1024)}" /proc/meminfo)
		load=$(cut -d" " -f1 /proc/loadavg)
		# busybox date has no %N: the kernel uptime in hundredths of a second instead
		a=$(tr -d . < /proc/uptime | cut -d" " -f1); ok=0; phai status > /dev/null 2>&1 && ok=1; b=$(tr -d . < /proc/uptime | cut -d" " -f1)
		crashed=$(rc-status --crashed 2> /dev/null | wc -l)
		disk=$(df / | awk "NR==2 {print \$5}" | tr -d %)
		kerr=$(dmesg | grep -ciE "ext4-fs error|i/o error|oops|panic|segfault")
		nightly=$(ls /var/backups/phai 2> /dev/null | grep -c -- -nightly)
		echo "$up,$mem,$load,$ok,$(( (b - a) * 10 )),$crashed,$disk,$kerr,$nightly"' 2> /dev/null)
	if [ -n "$line" ]; then
		echo "$(stamp),$line" >> "$csv"
		up=${line%%,*}
		if [ -n "$prev_up" ] && [ -n "$up" ] && [ "$up" -lt "$prev_up" ]; then
			log "FAIL UNPLANNED REBOOT: uptime fell from $prev_up s to $up s with no knock (see console-*.log)"
		fi
		prev_up=$up
	else
		echo "$(stamp),,,,0,,,,," >> "$csv"
		log "SAMPLE  no answer over SSH"
	fi
}

knock() {
	case $1 in
	cut)
		prev_up=""
		log "KNOCK cut: the power cut off"
		"$VB" controlvm "$VM" poweroff > /dev/null 2>&1
		sleep 5
		t0=$(now)
		if boot; then
			e=$($SSH 'dmesg | grep -ciE "ext4-fs error|i/o error"' 2> /dev/null)
			log "  PASS back and answering after $(($(now) - t0)) s; ext4/io errors in dmesg: $e"
		else
			log "  FAIL not back within 10 minutes"
		fi
		;;
	kill)
		log "KNOCK kill: phaid killed with -9"
		r=$($SSH 'kill -9 $(pidof phaid); i=0; while [ $i -lt 10 ]; do sleep 0.5; phai status > /dev/null 2>&1 && { echo back $i; exit; }; i=$((i + 1)); done; echo gone' 2> /dev/null)
		case "$r" in back*) log "  PASS phaid back (${r#back } half-seconds)" ;; *) log "  FAIL phaid not back: $r" ;; esac
		;;
	full)
		log "KNOCK full: the disk filled"
		r=$($SSH '
			dd if=/dev/zero of=/var/tmp/phai-soak-fill bs=1M 2> /dev/null; sync
			pct=$(df / | awk "NR==2 {print \$5}")
			st=fail; phai status > /dev/null 2>&1 && st=ok
			bk=$(phai backup 2>&1 | tail -n 1)
			rm -f /var/tmp/phai-soak-fill; sync
			st2=fail; phai status > /dev/null 2>&1 && st2=ok
			echo "full=$pct status=$st backup=[$bk] after=$st2"' 2> /dev/null)
		case "$r" in *"status=ok"*"after=ok"*) log "  PASS $r" ;; *) log "  FAIL $r" ;; esac
		;;
	reboot)
		prev_up=""
		log "KNOCK reboot: a clean restart"
		$SSH 'reboot' > /dev/null 2>&1
		sleep 20
		t0=$(now)
		if wait_up 600; then log "  PASS back after $(($(now) - t0 + 20)) s"; else log "  FAIL not back"; fi
		;;
	esac
}

summary() {
	awk -F, -v start="$started" -v days="$days" '
		NR == 1 { next }
		{ n++ }
		$5 == 1 { ok++; ms[ok] = $6 + 0; if ($6 + 0 > maxms) maxms = $6 + 0 }
		$3 != "" { m = $3 + 0; if (mmin == "" || m < mmin) mmin = m; if (m > mmax) mmax = m; mlast = m; if (mfirst == "") mfirst = m }
		$9 != "" && $9 + 0 > kerr { kerr = $9 + 0 }
		$10 != "" { nightly = $10 }
		END {
			printf "Phai Server soak test, %d of %d days\n", (systime() - start) / 86400, days
			printf "samples: %d, phaid answered %d (%.2f%%), slowest answer %d ms\n", n, ok, (n ? ok * 100 / n : 0), maxms
			printf "memory in use: first %s MiB, last %s MiB, lowest %s, highest %s\n", mfirst, mlast, mmin, mmax
			printf "kernel errors seen (most at once): %d; nightly backups kept: %s\n", kerr, nightly
		}' "$csv" > "$dir/summary.txt"
	grep -c "PASS" "$events" | sed 's/^/knocks passed: /' >> "$dir/summary.txt"
	grep -c "FAIL" "$events" | sed 's/^/knocks or samples failed: /' >> "$dir/summary.txt"
}

log "START soak for $days days (ends $(date -d "@$end" '+%Y-%m-%d %H:%M' 2> /dev/null || echo $end))"
boot || log "FAIL the server does not start"
# the kernel speaks on the serial port too from the next start (the screen stays the main console)
$SSH 'for f in /boot/extlinux.conf /boot/grub/grub.cfg; do
	[ -f $f ] || continue
	grep -q console=ttyS0 $f && continue
	sed -i -e "/^[[:space:]]*APPEND / s/\$/ console=ttyS0,115200 console=tty0/" -e "/^[[:space:]]*linux / s/\$/ console=ttyS0,115200 console=tty0/" $f
done; grep -h console=ttyS0 /boot/extlinux.conf /boot/grub/grub.cfg 2> /dev/null | head -n 2' 2> /dev/null | sed 's/^/  boot line: /' | tee -a "$events"
if ! $SSH 'grep -q console=ttyS0 /proc/cmdline' 2> /dev/null; then
	log "  restarting once, so the kernel speaks on the serial port"
	$SSH 'reboot' > /dev/null 2>&1
	sleep 20
	wait_up 600 || log "FAIL not back after the first restart"
fi
prev_up=""
knocks="kill full cut reboot"
# grep -c prints 0 and fails when there is none: take its count alone
k=$(grep -c "KNOCK" "$events" 2> /dev/null)
k=${k:-0}
# the first knock half an hour in, then every 6 hours
last_knock=$(($(now) - 21600 + 1800))
last_sum=0
while [ "$(now)" -lt "$end" ]; do
	sample
	if [ $(($(now) - last_knock)) -ge 21600 ]; then
		set -- $knocks
		shift $((k % 4))
		knock "$1"
		k=$((k + 1))
		last_knock=$(now)
	fi
	if [ $(($(now) - last_sum)) -ge 3600 ]; then
		summary
		last_sum=$(now)
	fi
	sleep 600
done
summary
log "END"
cat "$dir/summary.txt"
