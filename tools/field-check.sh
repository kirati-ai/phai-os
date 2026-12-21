#!/bin/sh
# field-check.sh: what an installed Phai OS sees of the real machine it runs on, written to one text file
# so that it can be read afterwards on another computer (a USB stick carries it both ways).
#
#   sh /media/<stick>/field-check.sh        # as the person made at install; root is not needed
#
# It writes field-check-<date>.txt beside itself (or in $HOME when that place is read-only) and changes
# nothing on the machine. Nothing that tells who or where is written: no names, host name, MAC or IP
# addresses, Wi-Fi names, serial numbers or file contents; only the hardware's kind, its drivers and
# the system's own state.

here=$(cd "$(dirname "$0")" 2>/dev/null && pwd)
stamp=$(date +%Y%m%d-%H%M 2>/dev/null || echo now)
out="$here/field-check-$stamp.txt"
( : >"$out" ) 2>/dev/null || out="$HOME/field-check-$stamp.txt"

# Drops anything that looks like a MAC or an IPv4/IPv6 address, should a command print one
scrub() { sed -E 's/([0-9a-fA-F]{2}:){5}[0-9a-fA-F]{2}/<mac>/g; s/\b([0-9]{1,3}\.){3}[0-9]{1,3}\b/<ip>/g; s/\b([0-9a-fA-F]{1,4}:){2,7}[0-9a-fA-F]{0,4}\b/<ip6>/g'; }
section() { printf '\n== %s ==\n' "$1"; }
# Runs a command and scrubs it; says so when the command is missing or refuses (needs root)
run() { if command -v "$1" >/dev/null 2>&1; then o=$("$@" 2>&1); r=$?; printf '%s\n' "$o" | scrub; [ $r -eq 0 ] || echo "($1: exit $r; some of it may need root)"; else echo "($1: not on this machine)"; fi; }
file() { [ -r "$1" ] && scrub <"$1"; }

{
	echo "Phai OS field check $(date -u +%Y-%m-%dT%H:%MZ 2>/dev/null)"

	section "system"
	file /etc/os-release | grep -E '^(PRETTY_NAME|VERSION_ID|PHAI_STAGE)='
	echo "kernel: $(uname -r) $(uname -m)"
	awk '{printf "uptime: %d s\n", $1}' /proc/uptime 2>/dev/null
	grep -m1 'model name' /proc/cpuinfo 2>/dev/null
	echo "cpus: $(grep -c ^processor /proc/cpuinfo 2>/dev/null)"
	[ -d /sys/firmware/efi ] && echo "boot: UEFI" || echo "boot: BIOS"
	[ -r /sys/firmware/efi/efivars ] && for v in /sys/firmware/efi/efivars/SecureBoot-*; do
		[ -r "$v" ] && echo "secure boot: $(od -An -tu1 -j4 -N1 "$v" | tr -d ' ')"
	done

	section "memory and disk"
	run free -m
	run df -h /

	section "pci devices (class vendor:device driver)"
	for d in /sys/bus/pci/devices/*; do
		[ -r "$d/vendor" ] || continue
		drv=none
		[ -e "$d/driver" ] && drv=$(basename "$(readlink "$d/driver")")
		echo "$(cat "$d/class") $(cut -c3- "$d/vendor"):$(cut -c3- "$d/device") $drv"
	done

	section "usb devices (vendor:product name driver)"
	for d in /sys/bus/usb/devices/*; do
		[ -r "$d/idVendor" ] || continue
		name=$(cat "$d/product" 2>/dev/null)
		drv=""
		for i in "$d"/*:*; do [ -e "$i/driver" ] && drv="$drv $(basename "$(readlink "$i/driver")")"; done
		echo "$(cat "$d/idVendor"):$(cat "$d/idProduct") ${name:-?} ${drv:- none}"
	done

	section "network interfaces (name kind state driver)"
	for n in /sys/class/net/*; do
		[ -e "$n" ] || continue
		nm=$(basename "$n"); [ "$nm" = lo ] && continue
		kind=wired; [ -d "$n/wireless" ] || [ -d "$n/phy80211" ] && kind=wifi
		drv=none; [ -e "$n/device/driver" ] && drv=$(basename "$(readlink "$n/device/driver")")
		echo "$nm $kind $(cat "$n/operstate" 2>/dev/null) $drv"
	done
	command -v rfkill >/dev/null && run rfkill list

	section "screen"
	for c in /sys/class/drm/card*; do
		[ -e "$c/device/driver" ] && echo "$(basename "$c"): $(basename "$(readlink "$c/device/driver")")"
	done
	for s in /sys/class/drm/card*-*/status; do
		[ -r "$s" ] && echo "$(basename "$(dirname "$s")"): $(cat "$s") $(head -1 "$(dirname "$s")/modes" 2>/dev/null)"
	done

	section "sound"
	file /proc/asound/cards || echo "no sound card"

	section "missing firmware and errors from the kernel"
	if dmesg >/dev/null 2>&1; then
		dmesg | grep -iE 'firmware|failed|error|i915|amdgpu|nouveau|iwlwifi|rtw|ath' | grep -viE 'ACPI Error: AE_NOT_FOUND' | tail -60 | scrub
	else
		echo "(the kernel's messages need root here: run this once more with doas, or leave it)"
	fi

	section "services"
	run rc-status --all

	section "listening ports"
	run netstat -ltnu

	section "firewall"
	run phai-fw show

	section "phai status"
	run phai status

	section "boot"
	file /var/log/phai-init.log | tail -40
} >"$out"

echo "written: $out"
echo "เขียนแล้ว: $out"
