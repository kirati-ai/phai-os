#!/bin/sh
# Phai's Wi-Fi tested in QEMU, with no Wi-Fi card: two radios of the kernel's mac80211_hwsim (in
# the CD's modloop), wlan1 an access point run by iwd itself (WPA2, "PhaiTest", password
# 12345678), wlan0 joined to it by `phai-wifi join` as แผงควบคุม does, and phai-dhcp's address
# from a test DHCP server (phai-dhcp's examples/test-server) on wlan1. Run on the VM, as root:
#
#   sh wifi-test.sh setup     the radios and the access point
#   sh wifi-test.sh join      phai-wifi scan, join, and the address (needs setup)
#
# (phai-wifi, 2026-12-06; desktop/HANDOFF.md.)
set -u
AP=PhaiTest
PASS=12345678

case "${1:-}" in
setup)
	modprobe mac80211_hwsim radios=2 || exit 1
	i=0
	until [ -d /sys/class/net/wlan1 ]; do i=$((i+1)); [ $i -gt 50 ] && { echo "no wlan1"; exit 1; }; sleep 0.1; done
	sleep 2
	# the access point: its profile (iwd.ap(5)), the device in AP mode, started
	mkdir -p /var/lib/iwd/ap
	printf '[Security]\nPassphrase=%s\n' "$PASS" > /var/lib/iwd/ap/$AP.ap
	iwctl device wlan1 set-property Mode ap || exit 1
	sleep 1
	iwctl ap wlan1 start-profile $AP || exit 1
	ip addr add 10.9.0.1/24 dev wlan1
	ip link set wlan1 up
	mac=$(cat /sys/class/net/wlan0/address)
	/root/test-server 10.9.0.1 "$mac" > /root/test-server.log 2>&1 &
	# wlan0 came after boot: the phai-wifi service again, so phai-dhcp watches it
	phai-rc run /etc/init.d/phai-wifi restart
	echo "setup: $AP on wlan1 (10.9.0.1), wlan0 $mac"
	;;
join)
	phai-wifi status
	phai-wifi scan
	t0=$(date +%s)
	echo "$PASS" | phai-wifi join $AP || exit 1
	i=0
	until ip -4 addr show wlan0 | grep -q 'inet '; do i=$((i+1)); [ $i -gt 200 ] && { echo "no address"; exit 1; }; sleep 0.1; done
	echo "address after $(( $(date +%s) - t0 )) s:"
	ip -4 addr show wlan0 | grep inet
	ping -c 2 -W 2 10.9.0.1
	phai-wifi status
	ls -l /var/lib/iwd/
	cat /root/test-server.log
	;;
*)
	echo "usage: wifi-test.sh setup | join" >&2
	exit 2
	;;
esac
