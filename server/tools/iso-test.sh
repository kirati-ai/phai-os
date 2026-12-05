#!/bin/sh
# Boots a Phai Server ISO in a VirtualBox VM of its own and checks it
# (tests T3-T10 of server/docs/blueprint-stage1.md, and milestones ก2 and ก5 of
# docs/blueprint.md section 4 when the CD has them). Windows, Git Bash.
#
#   server/tools/iso-test.sh server/out/phai-server-0.1.0-x86_64-test.iso bios 2048
#   server/tools/iso-test.sh server/out/phai-server-0.1.0-x86_64-test.iso efi 2048
#   server/tools/iso-test.sh server/out/phai-server-0.1.0-x86_64-test.iso bios 1024
#   server/tools/iso-test.sh server/out/phai-server-0.1.0-x86_64.iso bios 2048 nokey
#
# A test CD (PHAI_TEST_KEY=1) is checked over SSH. "nokey" boots a CD to give
# away and checks that this computer's key cannot log in (T9).
# The VM is Phai-OS-Server-Test (made here if missing, SSH at host port 2224,
# its pages at host port 8080, a second card on VirtualBox's host-only network),
# not Phai Suite's Phai-Server-Test. Pictures go to server/out/shots/.
set -eu

# server/ (iso/, out/) and the workspace root above it (Cargo.toml, target/)
server=$(cd "$(dirname "$0")/.." && pwd)
root=$(cd "$server/.." && pwd)
VB="${VBOXMANAGE:-/c/Program Files/Oracle/VirtualBox/VBoxManage.exe}"
VM=Phai-OS-Server-Test
PORT=2224
WEB=8082  # not 8080: Alpine-Phai (Phai Suite) forwards that one
KEY="$HOME/.ssh/alpine-phai_ed25519"
SSH="ssh -i $KEY -p $PORT -o ConnectTimeout=5 -o BatchMode=yes -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR root@127.0.0.1"

iso=${1:?usage: iso-test.sh <iso> <bios|efi> <memory MB> [nokey]}
firmware=${2:-bios}
memory=${3:-2048}
mode=${4:-key}
case "$iso" in /*|?:*) ;; *) iso="$PWD/$iso" ;; esac
[ -f "$iso" ] || { echo "iso-test: no file $iso" >&2; exit 1; }
version=$(sed -n '/^\[workspace.package\]/,/^\[/ s/^version *= *"\(.*\)"/\1/p' "$root/Cargo.toml")
shots="$server/out/shots"
mkdir -p "$shots"
tag="$firmware-$memory-$mode"
fails=0
pass() { echo "PASS  $*"; }
fail() { echo "FAIL  $*"; fails=$((fails + 1)); }

if ! "$VB" showvminfo "$VM" > /dev/null 2>&1; then
	echo ">>> Making VM $VM"
	"$VB" createvm --name "$VM" --ostype Linux_64 --register > /dev/null
	"$VB" storagectl "$VM" --name SATA --add sata --portcount 2
	"$VB" modifyvm "$VM" --cpus 2 --nic1 nat --natpf1 "ssh,tcp,,$PORT,,22" \
		--graphicscontroller vmsvga --vram 16 --audio-enabled off --boot1 dvd --boot2 none
fi
"$VB" controlvm "$VM" poweroff > /dev/null 2>&1 || true
"$VB" modifyvm "$VM" --memory "$memory" --firmware "$firmware" --nic1 nat --boot1 dvd --boot2 none
# the pages through NAT, and a card on the host-only network so this computer finds NAME.local
for rule in ssh web; do "$VB" modifyvm "$VM" --natpf1 delete $rule > /dev/null 2>&1 || true; done
"$VB" modifyvm "$VM" --natpf1 "ssh,tcp,,$PORT,,22"
"$VB" modifyvm "$VM" --natpf1 "web,tcp,,$WEB,,80"
"$VB" modifyvm "$VM" --nic2 hostonly --hostonlyadapter2 "VirtualBox Host-Only Ethernet Adapter" > /dev/null 2>&1 || true
"$VB" storageattach "$VM" --storagectl SATA --port 0 --device 0 --type dvddrive --medium "$(cygpath -w "$iso" 2> /dev/null || echo "$iso")"

echo ">>> Booting $(basename "$iso") ($firmware, $memory MB)"
start=$(date +%s)
"$VB" startvm "$VM" --type headless > /dev/null

if [ "$mode" = nokey ]; then
	# T9: the CD answers on SSH, but this computer's key is not let in
	tries=0
	until ssh -p $PORT -o ConnectTimeout=5 -o BatchMode=yes -o StrictHostKeyChecking=no \
		-o UserKnownHostsFile=/dev/null -o LogLevel=ERROR root@127.0.0.1 true 2>&1 | grep -q -i 'denied'; do
		tries=$((tries + 1))
		[ $tries -lt 90 ] || break
	done
	if $SSH true 2> /dev/null; then fail "T9 the key logged in on a CD to give away"; else pass "T9 no test key on this CD"; fi
else
	tries=0
	until $SSH true 2> /dev/null; do
		tries=$((tries + 1))
		[ $tries -lt 90 ] || { fail "no SSH after $tries tries"; break; }
	done
	echo "      up after $(( $(date +%s) - start )) s"

	out=$($SSH 'phai status' 2>&1 || true)
	echo "$out" | sed 's/^/      /'
	echo "$out" | head -n 1 | grep -q "Phai Server $version" && pass "T5 phai status says Phai Server $version" || fail "T5 phai status: $(echo "$out" | head -n 1)"

	v=$($SSH 'phai --version; . /etc/phai-release; echo "$VERSION_ID"' 2>&1 | tr '\n' ' ')
	[ "$v" = "phai $version $version " ] && pass "T6 versions agree: $version" || fail "T6 versions: $v"

	a=$($SSH '. /etc/phai-release; echo "$ID_LIKE"; apk --version | cut -d" " -f1; rc-status --crashed | wc -l' 2>&1 | tr '\n' ' ')
	[ "$a" = "alpine apk-tools 0 " ] && pass "T7 still Alpine, apk works, no crashed service" || fail "T7: $a"

	n=$($SSH 'date +%z; ip -4 addr show eth0 | grep -c "inet "; nft list ruleset | grep "dport" | grep "accept" | grep -o "tcp dport [0-9]*" | sort -u | tr "\n" ,' 2>&1 | tr '\n' ' ')
	# Alpine's own rule rejects 113 (ident) at once so it fails fast; rejected is closed.
	[ "${n% }" = "+0700 1 tcp dport 22,tcp dport 80," ] && pass "T8 Thai time, an address, only ports 22 and 80 accepted (and UDP 5353)" || fail "T8: $n"

	# In use as htop counts it (phai-sys parse_meminfo); the old measure is shown beside it
	m=$($SSH 'awk "/^MemTotal/ {t=\$2} /^MemFree/ {f=\$2} /^Buffers/ {b=\$2} /^Cached/ {c=\$2} /^SReclaimable/ {r=\$2} /^Shmem:/ {s=\$2} END {print int((t-f-b-c-r+s)/1024)}" /proc/meminfo' 2>&1)
	old_m=$($SSH 'awk "/MemTotal/ {t=\$2} /MemAvailable/ {a=\$2} END {print int((t-a)/1024)}" /proc/meminfo' 2>&1)
	echo "      total minus available (with the kernel's reserve and the CD's cache): $old_m MiB"
	echo "      used: $m MiB; the five largest:"
	$SSH 'ps -o rss,comm | sort -rn | head -n 5' 2>&1 | sed 's/^/        /'
	# Target on the CD, whose root is in RAM: 120 MiB (docs/blueprint.md 7.1, decision 39);
	# 100 MiB is for the installed disk on a real machine, measured at ก7.
	[ "$m" -le 120 ] 2> /dev/null && pass "T10 $m MiB used (target 120 on the CD)" || fail "T10 $m MiB used (target 120 on the CD)"

	# Milestone ก2 (docs/blueprint.md section 4), on a CD that has phaid
	if $SSH 'command -v phaid' > /dev/null 2>&1; then
		g=$($SSH 'phai status | tail -n 1' 2>&1)
		echo "      $g"
		echo "$g" | grep -q "^phaid     $version running" && pass "G2a phai status asked phaid through its socket" || fail "G2a: $g"
		r=$($SSH 'phai ask reboot; echo "exit $?"' 2>&1 | tr '\n' ' ')
		echo "$r" | grep -q "unknown-command" && echo "$r" | grep -q "exit 1" && pass "G2b a command not in the list is refused" || fail "G2b: $r"
		u=$($SSH 'adduser -D -H phaitest > /dev/null 2>&1; su -s /bin/sh phaitest -c "phai ask ping"; echo "exit $?"; ls -l /run/phaid.sock' 2>&1 | tr '\n' ' ')
		echo "$u" | grep -q "Permission denied" && echo "$u" | grep -q "srw------- " && pass "G2c a user who is not root cannot open the socket (0600)" || fail "G2c: $u"
		k=$($SSH 'phai status --json | grep -o "\"rss_kib\":[0-9]*" | cut -d: -f2' 2>&1)
		[ "$k" -le 10240 ] 2> /dev/null && pass "G2d phaid uses $k KiB (target 10 MiB)" || fail "G2d phaid uses $k KiB"
		# phaid alone: 110 (ก2); once it answers pages and mDNS the machine's target is ก5's 120
		target=110
		$SSH 'netstat -lnt | grep -q ":80 "' 2> /dev/null && target=120
		[ "$m" -le $target ] 2> /dev/null && pass "G2e $m MiB used with phaid (target $target)" || fail "G2e $m MiB used with phaid (target $target)"
		re=$($SSH 'a=$(pidof phaid); kill $a; sleep 3; b=$(pidof phaid); echo "$a $b"; phai ask ping' 2>&1 | tr '\n' ' ')
		set -- $re
		[ -n "${1:-}" ] && [ -n "${2:-}" ] && [ "$1" != "$2" ] && [ "${3:-}" = "{}" ] && pass "G2f killed (pid $1), OpenRC started it again (pid $2), it answers" || fail "G2f: $re"
	fi

	# Milestone ก5 (docs/blueprint.md section 4, docs/admin.md), on a CD whose phaid answers pages
	if $SSH 'netstat -lnt | grep -q ":80 "' 2> /dev/null; then
		W="http://127.0.0.1:$WEB"
		page="$server/out/g5-page.html"
		h=$(curl -s -D - -o "$page" "$W/phai/" | tr -d '\r')
		echo "$h" | grep -q "^HTTP/1.1 200" && echo "$h" | grep -q "^Server: phaid" && grep -q '<html lang="th">' "$page" && grep -q 'ปกติ' "$page" && pass "G5a the status page, in Thai, from phaid" || fail "G5a: $(echo "$h" | head -n 1)"
		p=$($SSH 'echo $(ps -o comm | grep -c php) $(netstat -lntp | grep ":80 " | grep -c phaid)' 2>&1)
		[ "$p" = "0 1" ] && pass "G5b no PHP: phaid itself answers port 80" || fail "G5b php processes, phaid on 80: $p"
		pin=$($SSH 'phai pin' 2>&1)
		wrong=$(curl -s -o /dev/null -w '%{http_code} %{time_total}' -d pin=000000 "$W/phai/login")
		case "$wrong" in "403 "[1-9].*) pass "G5c a wrong PIN refused after 1 s ($wrong)" ;; *) fail "G5c wrong PIN: $wrong" ;; esac
		c=$(curl -s -D - -o /dev/null -d "pin=$pin" "$W/phai/login" | tr -d '\r' | sed -n 's/^Set-Cookie: phai_session=\([0-9a-f]*\);.*/\1/p')
		b=$(curl -s -o /dev/null -w '%{http_code}' -b "phai_session=$c" "$W/phai/backup")
		[ ${#c} -eq 32 ] && [ "$b" = 200 ] && pass "G5d the PIN on the screen signs in (a 128-bit session)" || fail "G5d session '$c', backup page $b"
		f=$(curl -s -o /dev/null -w '%{http_code}' -b "phai_session=$c" -H 'Origin: http://elsewhere.example' -d 'do=shutdown&sure=yes' "$W/phai/power")
		[ "$f" = 403 ] && pass "G5e a form from another site is refused" || fail "G5e: $f"
		host=$($SSH 'cat /etc/hostname' 2>&1)
		found=$($SSH 'phai find' 2>&1)
		echo "      $found"
		echo "$found" | grep -q "Phai Server $host .* $host.local " && pass "G5f phai find hears the machine by mDNS" || fail "G5f: $found"
		ip2=$($SSH 'ip link set eth1 up; udhcpc -i eth1 -n -q > /dev/null 2>&1; ip -4 addr show eth1 | sed -n "s/.*inet \([0-9.]*\).*/\1/p"' 2>&1 | tr -d '\r\n ')
		if [ -n "$ip2" ]; then
			# phaid looks again for addresses when a question comes from a network it did not know
			t=0
			until got=$(powershell -NoProfile -Command "Clear-DnsClientCache; (Resolve-DnsName -Name $host.local -Type A -ErrorAction Stop).IPAddress -join ','" 2> /dev/null | tr -d '\r\n ') && [ "$got" = "$ip2" ]; do
				t=$((t + 1)); [ $t -lt 20 ] || break; sleep 3
			done
			n=$(curl -s -o /dev/null -w '%{http_code}' "http://$host.local/phai/" || true)
			[ "$got" = "$ip2" ] && [ "$n" = 200 ] && pass "G5g this computer opens http://$host.local/phai/ ($ip2, mDNS)" || fail "G5g $host.local is '$got', not $ip2; page $n"
		else
			echo "      (no host-only address: G5g skipped)"
		fi
	fi
fi

"$VB" controlvm "$VM" screenshotpng "$(cygpath -w "$shots/$tag.png" 2> /dev/null || echo "$shots/$tag.png")" > /dev/null 2>&1 &&
	echo "      picture: server/out/shots/$tag.png (T3/T4: the logo and Phai Server $version)"
"$VB" controlvm "$VM" poweroff > /dev/null 2>&1 || true
echo ">>> $fails failed"
[ $fails -eq 0 ]
