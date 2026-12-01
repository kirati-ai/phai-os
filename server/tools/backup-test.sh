#!/bin/sh
# Milestone ก4 (docs/blueprint.md section 4): phai backup / phai restore on an installed Phai
# Server. Windows, Git Bash, VirtualBox; VM Phai-OS-Server-Test with the disk that
# server/tools/install-test.sh leaves (installed with this computer's key, not `nonet`).
#
#   server/tools/backup-test.sh
#
# Builds phai, phaid and the bad-backup maker (crates/phai-backup/examples/craft.rs) for Alpine,
# boots the disk, puts the new phai and phaid on it, runs server/tools/backup-test-vm.sh there,
# and powers the VM off again.
set -eu

server=$(cd "$(dirname "$0")/.." && pwd)
root=$(cd "$server/.." && pwd)
VB="${VBOXMANAGE:-/c/Program Files/Oracle/VirtualBox/VBoxManage.exe}"
VM=Phai-OS-Server-Test
PORT=2224
KEY="$HOME/.ssh/alpine-phai_ed25519"
O="-o ConnectTimeout=5 -o BatchMode=yes -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR"
SSH="ssh -i $KEY -p $PORT $O root@127.0.0.1"
SCP="scp -q -i $KEY -P $PORT $O"
musl="$root/target/x86_64-unknown-linux-musl/release"

if "$VB" list runningvms | grep -q "\"$VM\""; then
	echo "backup-test: $VM is running (another test?); not starting it twice" >&2
	exit 1
fi
echo ">>> Building for Alpine (musl)"
cargo build --offline --release --target x86_64-unknown-linux-musl --manifest-path "$root/Cargo.toml" -p phai -p phaid
cargo build --offline --release --target x86_64-unknown-linux-musl --manifest-path "$root/Cargo.toml" -p phai-backup --example craft

echo ">>> Booting the installed disk"
"$VB" storageattach "$VM" --storagectl SATA --port 0 --device 0 --type dvddrive --medium emptydrive
"$VB" modifyvm "$VM" --boot1 disk --boot2 none
"$VB" startvm "$VM" --type headless > /dev/null
trap '"$VB" controlvm "$VM" poweroff > /dev/null 2>&1 || true' EXIT
t=0
until $SSH true 2> /dev/null; do t=$((t + 1)); [ $t -lt 90 ] || { echo "no SSH" >&2; exit 1; }; done
$SSH 'phai status | grep -q "installed on"' || { echo "backup-test: the VM's disk is not installed (run install-test.sh bios)" >&2; exit 1; }

echo ">>> The new phai and phaid"
# phaid is running: copied beside it, then swapped while the service is stopped
$SCP "$musl/phai" "$musl/phaid" "$musl/examples/craft" root@127.0.0.1:/tmp/
$SSH 'rc-service phaid stop > /dev/null && mv /tmp/phai /tmp/phaid /usr/local/bin/ && mv /tmp/craft /usr/local/bin/phai-craft-test && chmod 755 /usr/local/bin/phai /usr/local/bin/phaid /usr/local/bin/phai-craft-test && rc-service phaid start > /dev/null'
$SSH 'phai ask version'

$SSH 'sh -s' < "$server/tools/backup-test-vm.sh"
