#!/bin/sh
# Boots a Phai Server ISO in a VirtualBox VM of its own and checks it
# (tests T3-T10 of server/docs/blueprint-stage1.md). Windows, Git Bash.
#
#   server/tools/iso-test.sh server/out/phai-server-0.1.0-x86_64-test.iso bios 2048
#   server/tools/iso-test.sh server/out/phai-server-0.1.0-x86_64-test.iso efi 2048
#   server/tools/iso-test.sh server/out/phai-server-0.1.0-x86_64-test.iso bios 1024
#   server/tools/iso-test.sh server/out/phai-server-0.1.0-x86_64.iso bios 2048 nokey
#
# A test CD (PHAI_TEST_KEY=1) is checked over SSH. "nokey" boots a CD to give
# away and checks that this computer's key cannot log in (T9).
# The VM is Phai-OS-Server-Test (made here if missing, SSH at host port 2224),
# not Phai Suite's Phai-Server-Test. Pictures go to server/out/shots/.
set -eu

# server/ (iso/, out/) and the workspace root above it (Cargo.toml, target/)
server=$(cd "$(dirname "$0")/.." && pwd)
root=$(cd "$server/.." && pwd)
VB="${VBOXMANAGE:-/c/Program Files/Oracle/VirtualBox/VBoxManage.exe}"
VM=Phai-OS-Server-Test
PORT=2224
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
"$VB" modifyvm "$VM" --memory "$memory" --firmware "$firmware"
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

	n=$($SSH 'date +%z; ip -4 addr show eth0 | grep -c "inet "; nft list ruleset | grep -o "tcp dport [0-9]*" | sort -u | tr "\n" ,' 2>&1 | tr '\n' ' ')
	[ "$n" = "+0700 1 tcp dport 22, " ] && pass "T8 Thai time, an address, only port 22 open" || fail "T8: $n"

	m=$($SSH 'awk "/MemTotal/ {t=\$2} /MemAvailable/ {a=\$2} END {print int((t-a)/1024)}" /proc/meminfo' 2>&1)
	echo "      used: $m MiB; the five largest:"
	$SSH 'ps -o rss,comm | sort -rn | head -n 5' 2>&1 | sed 's/^/        /'
	[ "$m" -le 100 ] 2> /dev/null && pass "T10 $m MiB used (target 100)" || fail "T10 $m MiB used (target 100)"
fi

"$VB" controlvm "$VM" screenshotpng "$(cygpath -w "$shots/$tag.png" 2> /dev/null || echo "$shots/$tag.png")" > /dev/null 2>&1 &&
	echo "      picture: server/out/shots/$tag.png (T3/T4: the logo and Phai Server $version)"
"$VB" controlvm "$VM" poweroff > /dev/null 2>&1 || true
echo ">>> $fails failed"
[ $fails -eq 0 ]
