#!/bin/sh -e
# Builds Phai Desktop's overlay (apkovl): the settings, services and files the live CD applies at
# boot. The Server's genapkovl-phai-server.sh is the model.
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

cp -R "$PHAI_SRC"/overlay/. "$tmp"/
find "$tmp" -type d -exec chmod 0755 {} +
find "$tmp" -type f -exec chmod 0644 {} +
# rc-service, rc-update, rc-status are phai-rc's (first in PATH), so they ask phai-init, which
# runs the services; Alpine's own stay in /sbin and /bin for the way back (phai-rc hands over to
# them when phai-init is not PID 1)
mkdir -p "$tmp"/usr/local/sbin
for n in rc-service rc-update rc-status; do
	ln -s ../bin/phai-rc "$tmp"/usr/local/sbin/$n
done
chmod 0755 "$tmp"/usr/local/bin/* "$tmp"/etc/init.d/phai-display "$tmp"/etc/init.d/phai-ntp "$tmp"/etc/init.d/phai-update "$tmp"/etc/init.d/phai-cron "$tmp"/etc/init.d/phai-wifi "$tmp"/etc/init.d/phai-bluetooth "$tmp"/etc/init.d/phai-fw "$tmp"/usr/libexec/ifupdown-ng/phai-dhcp "$tmp"/etc/acpi/PWRF/00000080 "$tmp"/etc/periodic/daily/phai-logs "$tmp"/etc/periodic/weekly/phai-apps
chown -R root:root "$tmp"

# Phai's look for programs (GTK colours, the terminal's) lives in /etc/skel: every new person's
# home gets it (adduser), and root's too, for a machine where no person is named yet
mkdir -p "$tmp"/root
cp -R "$tmp"/etc/skel/.config "$tmp"/root/

# Phai's name (desktop/docs/plan.md ด7); /etc/os-release stays Alpine's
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
NAME="Phai Desktop"
ID=phai
ID_LIKE=alpine
VERSION_ID=$PHAI_VERSION
VERSION="$PHAI_VERSION$shown_stage"
PRETTY_NAME="Phai Desktop $PHAI_VERSION$shown_stage"
${stage_line}
VARIANT="Desktop"
VARIANT_ID=desktop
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
# What runs from the CD, in RAM: the system, Phai's screen, fonts. Small, so a machine with 2 GB
# boots it (the whole set filled the RAM of a 1.5 GB test machine: "No space left on device").
makefile root:root 0644 "$tmp"/etc/apk/world <<EOF
alpine-base
chrony
dbus
dbus-openrc
dhcpcd
font-noto
font-noto-thai
ifupdown-ng
iwd
iwd-openrc
tzdata
EOF

# The programs, installed to the disk by phai-install (they are all on the CD, apks/)
mkdir -p "$tmp"/etc/phai
makefile root:root 0644 "$tmp"/etc/phai/desktop-packages <<EOF
adwaita-icon-theme
foot
hicolor-icon-theme
mpv
pipewire
pipewire-pulse
thunar
wireplumber
xkbcomp
xkeyboard-config
xwayland
EOF

# Thai time
ln -sf /usr/share/zoneinfo/Asia/Bangkok "$tmp"/etc/localtime
makefile root:root 0644 "$tmp"/etc/timezone <<EOF
Asia/Bangkok
EOF

# A test build only (PHAI_TEST_KEY=1): this computer's key may log in as root over SSH
if [ -s "$PHAI_SRC"/test-key.pub ]; then
	mkdir -p "$tmp"/root/.ssh
	chmod 0700 "$tmp"/root/.ssh
	makefile root:root 0600 "$tmp"/root/.ssh/authorized_keys < "$PHAI_SRC"/test-key.pub
	# and an SSH server to use it: Phai's own (ร6), as on the Server, on a test CD only
	rc_add phai-ssh default
	# run and watched by phai-init itself, as the Server's overlay has it; phai-install copies
	# /etc/phai and /etc/init.d/phai-ssh to the disk (the runlevel link is made where the script is)
	mkdir -p "$tmp"/etc/phai/services "$tmp"/etc/init.d
	makefile root:root 0644 "$tmp"/etc/phai/services/phai-ssh <<-EOF
	# Phai's SSH (ร6), on a test CD only
	run = /usr/local/bin/phai-ssh
	EOF
	makefile root:root 0755 "$tmp"/etc/init.d/phai-ssh <<-'EOF'
	#!/sbin/openrc-run
	# phai-ssh, on a test CD only (the Server's overlay has the same script)
	name="phai-ssh"
	description="Phai's SSH server"
	supervisor=supervise-daemon
	command=/usr/local/bin/phai-ssh
	respawn_delay=2
	respawn_max=0
	output_log=/var/log/phai-ssh.log
	error_log=/var/log/phai-ssh.log
	depend() {
		need net
		after phai-fw firewall
		provide ssh-server
	}
	EOF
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
rc_add phai-fw boot  # Phai's firewall, every port closed (etc/phai/firewall.conf)
rc_add networking boot

rc_add acpid default
# Wi-Fi: the system bus, iwd on it, and phai-wifi giving each Wi-Fi interface phai-dhcp
rc_add dbus default
rc_add iwd default
rc_add phai-wifi default
rc_add phai-bluetooth default  # Bluetooth's owner (แผงควบคุม > บลูทูธ; nothing to do with no adapter)
rc_add phai-ntp default  # Phai's clock (ร1); chrony stays on the CD one release as the way back
rc_add phai-update default  # installs signed updates (docs/update-format.md 8)
rc_add phai-cron default  # Phai's cron (2026-12-09): the live CD too, as the installed system has it
# phaid on both editions, one way to the system's work (the owner, 2026-12-21: "ต้องเป็นชุดเดียวกัน"): on a
# Desktop it answers its root-only socket alone, no port on the network (phaid's main.rs)
rc_add phaid default
rc_add phai-display default

rc_add mount-ro shutdown
rc_add killprocs shutdown
rc_add savecache shutdown

dirs="etc usr"
[ -d "$tmp"/opt ] && dirs="$dirs opt"
[ -d "$tmp"/root ] && dirs="$dirs root"
tar -c -C "$tmp" $dirs | gzip -9n > $HOSTNAME.apkovl.tar.gz
