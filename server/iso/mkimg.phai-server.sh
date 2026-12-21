# mkimage profile for Phai Server (Phai OS, server edition): Alpine with
# Phai's own parts, every package on the CD so it boots without internet.
# build-iso.sh copies this file next to Alpine's mkimage.sh.
# Phai Suite's mkimg.phai.sh was the model; this one has no web stack and no
# graphics (stage 1 of server/docs/blueprint-stage1.md).

profile_phai_server() {
	profile_standard
	kernel_flavors="lts"
	kernel_addons=
	# the quiet boot, as the Desktop's (the owner, 2026-12-08: "อย่าลืม boot screen ด้วยนะ
	# ฉันไม่ชอบหน้าดำๆ"; decision 42: no black text screen for people): phai-init as PID 1
	# (Alpine's initramfs reads init= and switch_roots to it), the kernel silent, its words
	# and the CD initramfs's on the second console (Ctrl+Alt+F2, for rescue); phai-init's
	# boot screen (phai-splash) is the first picture. If phai-init fails it hands over to
	# /sbin/init (BusyBox init and OpenRC).
	kernel_cmdline="quiet loglevel=0 vt.global_cursor_default=0 console=tty2 init=/usr/local/bin/phai-init"
	# the boot menu's second entry: Alpine's init and OpenRC with their words, the way back
	kernel_cmdline_back="quiet"
	case "$ARCH" in
	arm*|aarch64)
		# ARM the same as x86_64 since 2026-12-21 (until then the ARM CD booted OpenRC
		# straight, with no phai-init, while the installed ARM disk booted phai-init): the first
		# serial port (ttyAMA0, QEMU's virt and most ARM boards and cloud machines) gets the
		# kernel's words too, before tty2, which stays /dev/console as on x86_64
		kernel_cmdline="quiet loglevel=0 vt.global_cursor_default=0 console=ttyAMA0 console=tty2 init=/usr/local/bin/phai-init"
		kernel_cmdline_back="console=ttyAMA0 console=tty0"
		;;
	esac
	syslinux_serial="0 115200"

	profile_abbrev="phai-server"
	title="Phai Server"
	desc="Phai OS, server edition, on Alpine Linux.
		Runs from RAM, without network."
	image_name="phai-server"
	arch="aarch64 x86_64"
	hostname="phai-server"
	apkovl="genapkovl-phai-server.sh"
	# no menu and no banner: it boots at once; holding Shift (or Alt) shows the boot: prompt,
	# where lts-recovery is the way back (the Desktop's, seen in QEMU on 2026-12-05)
	syslinux_timeout=10
	syslinux_prompt=0
	phai_bootmsg=

	# Reached from other machines, the right time, a closed firewall
	apks="$apks dhcpcd ifupdown-ng openssh chrony nftables nftables-openrc tzdata lsblk"
	# Wi-Fi, as the Desktop's: iwd joins, asked over the system bus by phai-wifi
	apks="$apks iwd iwd-openrc dbus dbus-openrc"
	# The sound of every program, and the admin's terminal (roles/common.list): on the CD for the disk
	apks="$apks alsa-ucm-conf pipewire pipewire-pulse wireplumber foot
		hicolor-icon-theme xwayland xkbcomp xkeyboard-config"
	# Firefox ESR for now, installed with the Server (the owner, 2026-12-19: "ใส่ firefox มาด้วย")
	apks="$apks firefox-esr adwaita-icon-theme font-noto font-noto-thai"
	# Rust (with gcc and musl-dev, which it takes): what Phai Studio and phs build programs with, offline
	# (the owner, 2026-12-19: "เอาเลย")
	apks="$apks rust cargo"
	# What installing to a hard disk offline will need (stage 2)
	apks="$apks linux-lts linux-firmware-none mkinitfs
		grub grub-efi efibootmgr dosfstools e2fsprogs e2fsprogs-extra"
	# Hardware support for real mini PCs and servers: their LAN (Realtek; Broadcom NetXtreme and
	# NetXtreme II, Chelsio, QLogic, Intel's old e100) and graphics (Intel, AMD); the owner,
	# 2026-12-09: "เพิ่มใน firmware เลย". Keep crates/phai-install's SERVER_FIRMWARE the same
	# (its test reads this list). Wi-Fi's too since 2026-12-19 (the owner: "เพิ่ม Wi-Fi เลย").
	phai_firmware="linux-firmware-rtl_nic
		linux-firmware-bnx2 linux-firmware-bnx2x linux-firmware-tigon
		linux-firmware-cxgb4 linux-firmware-qed linux-firmware-e100
		linux-firmware-i915 linux-firmware-xe
		linux-firmware-amdgpu linux-firmware-radeon
		linux-firmware-intel linux-firmware-rtw88 linux-firmware-rtw89 linux-firmware-rtlwifi
		linux-firmware-mediatek linux-firmware-ath10k linux-firmware-ath11k linux-firmware-ath12k
		linux-firmware-brcm linux-firmware-cypress
		linux-firmware-rtl_bt linux-firmware-qca linux-firmware-cirrus sof-firmware"
	apks="$apks $phai_firmware"
	# PHP for the web role's PHP sites (stage ว3, docs/web.md; Phai ERP's set, as Phai Suite's):
	# not run on the CD, installed on the disk (crates/phai-install's SERVER_PHP, which a test
	# keeps the same), started by phaid only while a site has php = yes
	phai_php="php85 php85-fpm php85-ctype php85-iconv php85-mbstring php85-openssl
		php85-session php85-sodium php85-xml php85-pdo php85-pdo_mysql php85-mysqli
		php85-dom php85-zip php85-curl php85-fileinfo"
	apks="$apks $phai_php"
	# syslinux and grub-bios exist only on x86, for legacy BIOS boot,
	# plus CPU microcode updates for Intel/AMD
	case "$ARCH" in
	x86|x86_64)
		apks="$apks syslinux grub-bios intel-ucode amd-ucode"
		# The graphics card's drivers (the owner, 2026-12-11: the login page's grove laid by the
		# card on both editions): not run on the CD, installed on the disk (crates/phai-install's
		# CARD_PACKAGES, which a test keeps the same); no card, or none of these: the processor draws
		phai_card="vulkan-loader mesa-vulkan-intel mesa-vulkan-ati"
		apks="$apks $phai_card"
		# LibreOffice for now (the owner, 2026-12-19; docs/decisions.md): on the CD, not
		# installed; the person in charge presses them in เพิ่มบริการ (crates/phaid's apps.rs). The same as
		# roles/server.list's `choice` lines (a test of crates/phai-install)
		phai_apps="libreoffice-writer libreoffice-calc libreoffice-impress libreoffice-lang-th libreoffice-gtk"
		apks="$apks $phai_apps"
		boot_addons="amd-ucode intel-ucode"
		initrd_ucode="/boot/amd-ucode.img /boot/intel-ucode.img"
		;;
	esac
}

# Alpine's build_section names its folder after every word it is given, so a long firmware list
# made a name over 255 bytes ("can't stat", 2026-12-09): the packages go by a variable instead,
# and the folder is named by the flavor and the checksum of the packages (id) alone.
build_phai_kernel() {
	build_kernel "$@" $phai_kernel_pkgs
}

# Only the firmware packages for mini PCs, not the huge linux-firmware
section_kernels() {
	local _f _a _pkgs
	for _f in $kernel_flavors; do
		_pkgs="linux-$_f linux-firmware-none $phai_firmware
			wireless-regdb $modloop_addons"
		for _a in $kernel_addons; do
			_pkgs="$_pkgs $_a-$_f"
		done
		# The id says everything the section is made from, since build-iso.sh keeps the section
		# between builds (the owner, 2026-12-09: "ทำ modloop เลย"): the packages and their versions,
		# the initramfs's features, update-kernel and mkinitfs on this machine, and the key the
		# modloop is signed with (a section made under another key would not verify on this CD).
		local id=$( (echo "$initfs_features::$_hostkeys"
			apk fetch --root "$APKROOT" --simulate alpine-base $_pkgs | sort
			checksum < "$(command -v update-kernel)"
			apk info -v mkinitfs squashfs-tools 2> /dev/null | sort
			checksum < "$PACKAGER_PRIVKEY.pub") | checksum)
		phai_kernel_pkgs="$_pkgs"
		build_section phai_kernel $ARCH $_f $id
		# build-iso.sh keeps the sections this build used, and only those
		echo "phai_kernel $ARCH $_f $id" | sed 's/[^a-zA-Z0-9]/_/g' >> "$WORKDIR/phai-kernel-used"
	done
}

# Logo shown by the BIOS bootloader before Linux starts, with the version
build_phai_bootmsg() {
	mkdir -p "$DESTDIR"/boot/syslinux
	# Centred on the 80x25 text screen. \f clears it; \017 and two hex
	# digits set the colour (0a: bright green, 07: back to grey).
	awk -v rel="$RELEASE" '
		function sp(n,  s) { s = ""; while (n-- > 0) s = s " "; return s }
		{ logo[NR] = $0; if (length($0) > lw) lw = length($0) }
		END {
			ver = "Phai Server " rel
			msg = "Press Enter to start, or wait 3 seconds."
			printf "\f"
			for (i = 0; i < int((25 - NR - 6) / 2); i++) print ""
			for (i = 1; i <= NR; i++) print sp(int((80 - lw) / 2)) "\0170a" logo[i] "\01707"
			print ""
			print sp(int((80 - length(ver)) / 2)) ver
			print ""
			print sp(int((80 - length(msg)) / 2)) msg
			print ""
		}' "$PHAI_SRC"/overlay/etc/phai/logo.txt > "$DESTDIR"/boot/syslinux/boot.msg
}

section_phai_bootmsg() {
	[ -n "$phai_bootmsg" ] || return 0
	[ "$ARCH" = x86 -o "$ARCH" = x86_64 ] || return 0
	build_section phai_bootmsg $RELEASE $(checksum < "$PHAI_SRC"/overlay/etc/phai/logo.txt)
}

# The CD's volume label, also used by the UEFI bootloader to find the CD
gen_volid() {
	printf "%s" "phai-server ${RELEASE%_rc*} $ARCH" | cut -c1-32
}

# Same as mkimg.base.sh, but shows boot.msg and names the entry Phai Server
syslinux_gen_config() {
	[ -z "$syslinux_serial" ] || echo "SERIAL $syslinux_serial"
	[ -z "$phai_bootmsg" ] || echo "DISPLAY /boot/syslinux/boot.msg"
	echo "TIMEOUT ${syslinux_timeout:-10}"
	echo "PROMPT ${syslinux_prompt:-1}"
	echo "DEFAULT ${kernel_flavors%% *}"

	local _f _p _initrd
	for _f in $kernel_flavors; do
		_initrd="/boot/initramfs-$_f"
		for _p in $initrd_ucode; do
			_initrd="$_p,$_initrd"
		done

		cat <<- EOF

		LABEL $_f
			MENU LABEL ${title:-Linux} $_f
			KERNEL /boot/vmlinuz-$_f
			INITRD $_initrd
			FDTDIR /boot/dtbs-$_f
			APPEND $initfs_cmdline $kernel_cmdline
		EOF
		[ -z "$kernel_cmdline_back" ] || cat <<- EOF

		LABEL $_f-recovery
			MENU LABEL ${title:-Linux} $_f (recovery)
			KERNEL /boot/vmlinuz-$_f
			INITRD $_initrd
			FDTDIR /boot/dtbs-$_f
			APPEND $initfs_cmdline $kernel_cmdline_back
		EOF
	done
}

# Same as mkimg.base.sh, but with a named menu entry and a 3 second wait (UEFI)
grub_gen_config() {
	local _f _p _initrd
	# hidden: Esc or Shift in that second shows the menu (the way back), on x86_64 and ARM alike
	if [ -n "$kernel_cmdline_back" ]; then
		echo "set timeout_style=hidden"
		echo "set timeout=1"
	else
		echo "set timeout=3"
	fi
	for _f in $kernel_flavors; do
		_initrd="/boot/initramfs-$_f"
		for _p in $initrd_ucode; do
			_initrd="$_p $_initrd"
		done

		cat <<- EOF

		menuentry "${title:-Linux} $RELEASE" {
			linux	/boot/vmlinuz-$_f $initfs_cmdline $kernel_cmdline
			initrd	$_initrd
		}
		EOF
		[ -z "$kernel_cmdline_back" ] || cat <<- EOF

		menuentry "${title:-Linux} $RELEASE (recovery)" {
			linux	/boot/vmlinuz-$_f $initfs_cmdline $kernel_cmdline_back
			initrd	$_initrd
		}
		EOF
	done
}
