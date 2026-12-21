#!/bin/sh -e
# Builds Phai Server's overlay (apkovl): the settings, services and files the
# live CD applies at boot. Based on Alpine's genapkovl-dhcp.sh, by way of
# Phai Suite's genapkovl-phai.sh.
# mkimage runs it with the hostname; build-iso.sh sets PHAI_SRC and PHAI_VERSION.

HOSTNAME="$1"
if [ -z "$HOSTNAME" ]; then
	echo "usage: $0 hostname"
	exit 1
fi
if [ -z "$PHAI_SRC" ] || [ ! -d "$PHAI_SRC"/overlay ] || [ -z "$PHAI_VERSION" ]; then
	echo "$0: PHAI_SRC must point at the iso folder and PHAI_VERSION be set" >&2
	exit 1
fi

cleanup() {
	rm -rf "$tmp"
}

makefile() {
	OWNER="$1"
	PERMS="$2"
	FILENAME="$3"
	cat > "$FILENAME"
	chown "$OWNER" "$FILENAME"
	chmod "$PERMS" "$FILENAME"
}

rc_add() {
	mkdir -p "$tmp"/etc/runlevels/"$2"
	ln -sf /etc/init.d/"$1" "$tmp"/etc/runlevels/"$2"/"$1"
}

tmp="$(mktemp -d)"
trap cleanup EXIT

# Files from overlay/ go in as they are. Modes are set here because copying
# through Windows loses them.
cp -R "$PHAI_SRC"/overlay/. "$tmp"/
find "$tmp" -type d -exec chmod 0755 {} +
find "$tmp" -type f -exec chmod 0644 {} +
# rc-service, rc-update, rc-status are phai-rc's (first in PATH), so they ask phai-init, which
# runs the services; OpenRC's own, in /sbin and /bin, started a second phaid beside phai-init's
# (2026-12-13). phai-rc hands over to OpenRC's when phai-init is not PID 1 (the way back)
mkdir -p "$tmp"/usr/local/sbin
for n in rc-service rc-update rc-status; do
	ln -s ../bin/phai-rc "$tmp"/usr/local/sbin/$n
done
chmod 0755 "$tmp"/etc/local.d/*.start "$tmp"/usr/local/bin/phai "$tmp"/usr/local/bin/phaid "$tmp"/usr/local/bin/phai-install "$tmp"/usr/local/bin/phai-display "$tmp"/usr/local/bin/phai-files "$tmp"/usr/local/bin/phai-win "$tmp"/usr/local/bin/phai-notes "$tmp"/etc/init.d/phaid "$tmp"/etc/periodic/daily/phai-backup "$tmp"/etc/periodic/daily/phai-sql "$tmp"/etc/periodic/weekly/phai-apps "$tmp"/etc/init.d/phai-display "$tmp"/usr/local/bin/phai-ntp "$tmp"/etc/init.d/phai-ntp "$tmp"/usr/local/bin/phai-update "$tmp"/etc/init.d/phai-update "$tmp"/usr/local/bin/phai-cron "$tmp"/etc/init.d/phai-cron "$tmp"/usr/local/bin/phai-dhcp "$tmp"/usr/local/bin/phai-dns "$tmp"/usr/local/bin/phai-roles "$tmp"/usr/local/bin/phai-web "$tmp"/usr/libexec/ifupdown-ng/phai-dhcp "$tmp"/usr/local/bin/phai-fw "$tmp"/etc/init.d/phai-fw "$tmp"/usr/local/bin/phai-ssh "$tmp"/usr/local/bin/phai-smb "$tmp"/usr/local/bin/phai-mail-server "$tmp"/etc/init.d/phai-ssh "$tmp"/etc/init.d/phai-wifi "$tmp"/usr/local/bin/phai-print "$tmp"/usr/local/bin/phai-init "$tmp"/usr/local/bin/phai-rc "$tmp"/usr/local/bin/phai-initramfs "$tmp"/usr/local/bin/phai-splash "$tmp"/etc/acpi/PWRF/00000080
# Every program in /usr/local/bin runs, named above or not: phai-sql-server (the database role,
# built from ../phai-sql) was not named and came on the CD as 0644, so a fresh install's role
# could not start ("Permission denied", found 2026-12-10). A program added later cannot miss it.
chmod 0755 "$tmp"/usr/local/bin/* "$tmp"/etc/init.d/phai-bluetooth
# Phai's look for programs, in root's home too: the admin's terminal runs as root
mkdir -p "$tmp"/root
cp -R "$tmp"/etc/skel/.config "$tmp"/root/
chown -R root:root "$tmp"

# Phai's name, in os-release format. Not /etc/os-release: on Alpine that file
# belongs to the alpine-release package, and an update would write over it.
# The release's stage (build-iso.sh's STAGE; docs/decisions.md 2026-12-21: Preview before Alpha): its own
# line, read by phai-sys and copied by phai-install; VERSION_ID stays numbers alone (phai-update compares them)
shown_stage= stage_line=
case "${PHAI_STAGE:-}" in
preview) shown_stage=" Preview" ;;
alpha) shown_stage=" Alpha" ;;
beta) shown_stage=" Beta" ;;
rc) shown_stage=" RC" ;;
esac
[ -z "${PHAI_STAGE:-}" ] || stage_line="PHAI_STAGE=$PHAI_STAGE"
makefile root:root 0644 "$tmp"/etc/phai-release <<EOF
NAME="Phai Server"
ID=phai
ID_LIKE=alpine
VERSION_ID=$PHAI_VERSION
VERSION="$PHAI_VERSION$shown_stage"
PRETTY_NAME="Phai Server $PHAI_VERSION$shown_stage"
${stage_line}
VARIANT="Server"
VARIANT_ID=server
HOME_URL="https://monrak.net/"
ANSI_COLOR="0;32"
EOF

makefile root:root 0644 "$tmp"/etc/hostname <<EOF
$HOSTNAME
EOF

mkdir -p "$tmp"/etc/network
makefile root:root 0644 "$tmp"/etc/network/interfaces <<EOF
auto lo
iface lo inet loopback

auto eth0
iface eth0 inet dhcp
	dhcp-program phai
	use phai-dhcp
EOF

mkdir -p "$tmp"/etc/apk
makefile root:root 0644 "$tmp"/etc/apk/world <<EOF
alpine-base
chrony
dbus
dbus-openrc
dhcpcd
ifupdown-ng
iwd
iwd-openrc
lsblk
nftables
nftables-openrc
openssh
tzdata
EOF

# Thai time
ln -sf /usr/share/zoneinfo/Asia/Bangkok "$tmp"/etc/localtime
makefile root:root 0644 "$tmp"/etc/timezone <<EOF
Asia/Bangkok
EOF

# A test build only (PHAI_TEST_KEY=1 in server/tools/iso-build.sh): this computer's
# key may log in as root, so the tests can reach the live CD. A CD to give
# away is built without it, and test T9 checks that it has none.
if [ -s "$PHAI_SRC"/test-key.pub ]; then
	mkdir -p "$tmp"/root/.ssh
	chmod 0700 "$tmp"/root/.ssh
	makefile root:root 0600 "$tmp"/root/.ssh/authorized_keys < "$PHAI_SRC"/test-key.pub
	echo "genapkovl: TEST BUILD - a root SSH key is on this CD" >&2
fi

rc_add devfs sysinit
rc_add dmesg sysinit
rc_add mdev sysinit
rc_add hwdrivers sysinit
rc_add modloop sysinit

# Nobody logs in with an empty password on the live CD (docs/security.md): Alpine's /etc/shadow leaves root's
# field empty, so a text console (Ctrl+Alt+F2) let anyone in as root. Before any getty starts (phai-init starts
# them after the runlevels), every empty field becomes `*`: no password matches it, a key still could. The live
# CD's text console then has no root login; the installer and the graphical setup run as services, not logins
mkdir -p "$tmp"/etc/init.d
makefile root:root 0755 "$tmp"/etc/init.d/phai-live-lock <<'LOCK'
#!/sbin/openrc-run
description="No account on the live CD logs in with an empty password"
start() {
	ebegin "Locking accounts with an empty password"
	sed -i -E 's/^([^:]+)::/\1:*:/' /etc/shadow
	eend $?
}
LOCK
rc_add phai-live-lock boot

rc_add hwclock boot
rc_add modules boot
rc_add sysctl boot
rc_add hostname boot
rc_add bootmisc boot
rc_add syslog boot
# The firewall goes up before the network does
rc_add phai-fw boot  # Phai's firewall (ร4); nftables stays on the CD one release as the way back
rc_add networking boot

rc_add acpid default
# Wi-Fi (the owner, 2026-12-19), as the Desktop's: the bus, iwd on it, phai-wifi giving the address
rc_add dbus default
rc_add iwd default
rc_add phai-wifi default
rc_add phai-bluetooth default  # keyboards, mice, headphones; nothing to do with no adapter
rc_add phai-ntp default  # Phai's clock (ร1); chrony stays on the CD one release as the way back
rc_add phai-update default  # installs signed updates (docs/update-format.md 8)
rc_add phai-cron default  # Phai's cron, in crond's place since 2026-12-09; BusyBox crond stays as the way back
# Phai's SSH (ร6) only on a TEST CD: its certificate is not whole (docs/security.md), so a CD for people listens on no
# SSH port; the admin turns it on (rc-update add phai-ssh default) when they want it. openssh stays as the way back
if [ -s "$PHAI_SRC"/test-key.pub ]; then rc_add phai-ssh default; fi
rc_add phaid default
rc_add phai-display default
rc_add local default

rc_add mount-ro shutdown
rc_add killprocs shutdown
rc_add savecache shutdown

# Phai Studio and its own programs
chmod 0755 "$tmp"/opt/phai-studio/phai-studio "$tmp"/opt/phai-studio/install.sh
dirs="etc usr opt"
[ -d "$tmp"/root ] && dirs="$dirs root"
tar -c -C "$tmp" $dirs | gzip -9n > $HOSTNAME.apkovl.tar.gz
