# mkimage profile for Phai Desktop (Phai OS, desktop edition, ด7): Alpine with Phai's display
# server starting on the screen at boot, every package on the CD so it boots without internet.
# server/iso/build-iso.sh (EDITION=desktop) copies this file next to Alpine's mkimage.sh.
# The Server's profile (server/iso/mkimg.phai-server.sh) is the model; the bootloader parts are
# the same with the Desktop's name.

profile_phai_desktop() {
	profile_standard
	kernel_flavors="lts"
	kernel_addons=
	# phai-init as PID 1 on the CD too (the owner, 2026-12-05: "OpenRC ไม่มีแล้วไม่ใช่เหรอ", "แก้ไขเลย"):
	# Alpine's initramfs reads init= (KOPT_init) and switch_roots to it; phai-init runs the CD's
	# runlevels (modloop through phai-rc) and starts the boot screen. If it fails it hands over to
	# /sbin/init (BusyBox init and OpenRC), the way back.
	# the quiet boot (the owner, 2026-12-05: "ถ้าเราไม่ให้เห็นว่า เราโหลดอะไรในหน้าดำๆ จะได้ไหม"): the kernel
	# prints nothing and shows no blinking cursor; phai-init's boot screen is the first picture
	# console=tty2: the kernel's and the CD initramfs's words (apk's progress bar) go to the
	# second console, for rescue (Ctrl+Alt+F2, blueprint 7.1 decision 42), not on the screen
	kernel_cmdline="quiet loglevel=0 vt.global_cursor_default=0 console=tty2 init=/usr/local/bin/phai-init"
	# the boot menu's second entry: Alpine's init and OpenRC, the way back for one release
	# (docs/init.md 8), as the installed disk has it
	kernel_cmdline_back="quiet"
	syslinux_serial="0 115200"

	profile_abbrev="phai-desktop"
	title="Phai Desktop"
	desc="Phai OS, desktop edition, on Alpine Linux.
		Runs from RAM: Phai's own display, Thai first."
	image_name="phai-desktop"
	arch="x86_64"
	hostname="phai-desktop"
	apkovl="genapkovl-phai-desktop.sh"
	# no menu: it boots at once; holding Shift (or Alt) shows the boot: prompt, where
	# lts-recovery is the way back
	syslinux_timeout=10
	syslinux_prompt=0
	# no banner before the boot (the quiet boot: syslinux shows its DISPLAY file even with no
	# prompt; seen in QEMU on 2026-12-05); build_phai_bootmsg stays for the recovery prompt's help
	phai_bootmsg=

	# The network and the right time
	apks="$apks dhcpcd ifupdown-ng chrony tzdata"
	# Wi-Fi (the owner's laptop has no network socket; 2026-12-06 "Yes, download iwd"): iwd joins
	# the network, asked over the system bus by phai-wifi; phai-dhcp gives the address
	apks="$apks iwd iwd-openrc dbus-openrc"
	# a test CD only (PHAI_TEST_KEY=1 in desktop/tools/iso-build.sh): an SSH server for the tests
	# What installing to a hard disk offline needs (phai-install, the installer window)
	apks="$apks linux-lts linux-firmware-none mkinitfs grub grub-efi grub-bios efibootmgr dosfstools e2fsprogs e2fsprogs-extra"
	# Programs to show in windows until Phai's own come from Phai Studio (temporary: Alpine's C
	# programs, decision 38). Their fonts: Noto Sans Thai.
	apks="$apks weston-clients font-noto-thai"
	# The graphics card's drivers (the owner, 2026-12-11: the login page's grove laid by the card on
	# both editions): installed on the disk (crates/phai-install's CARD_PACKAGES, which a test keeps
	# the same); no card, or none of these: the processor draws
	phai_card="vulkan-loader mesa-vulkan-intel mesa-vulkan-ati"
	apks="$apks $phai_card"
	# Latin fonts and D-Bus. No Wine since 2026-12-14 (the owner: "ไม่เอาโปรแกรมที่ไม่ใช่ linux มาติดตั้งละ",
	# "เอาออกด้วย"); WITH_WINE=1 puts it back
	apks="$apks font-noto dbus"
	[ "${WITH_WINE:-}" = 1 ] && apks="$apks wine"
	# Firefox ESR and LibreOffice for now (the owner, 2026-12-19: "ดาวน์โหลดและทำเลย"; docs/decisions.md),
	# until Phai Browser and Phai Office are finished: installed on the disk (roles/desktop.list, which a
	# test of crates/phai-install keeps the same)
	phai_apps="firefox-esr libreoffice-writer libreoffice-calc libreoffice-impress libreoffice-lang-th libreoffice-gtk"
	apks="$apks $phai_apps"
	# X11 programs on Phai's Wayland (ด8; the owner, 2026-12-11: "อนุญาต ดาวน์โหลดทั้งหมดเลย"):
	# Xwayland, started by phai-display only when an X program connects (crates/phai-display's
	# xwayland.rs; phai-display is its window manager, crates/phai-x11); its keymaps need xkbcomp
	apks="$apks xwayland xkbcomp xkeyboard-config"
	# Rust (with gcc and musl-dev, which it takes): what Phai Studio and phs build programs with, offline
	# (the owner, 2026-12-19: "เอาเลย")
	apks="$apks rust cargo"
	# Everyday programs until Phai's own come through Studio (the owner: "อนุญาต จัดให้หมดเลย"):
	# files, films and music with sound, terminal
	apks="$apks thunar
		mpv pipewire wireplumber pipewire-pulse foot
		adwaita-icon-theme hicolor-icon-theme"
	# Screens of real computers (Intel, AMD) besides the VM's; Intel's Wi-Fi and Bluetooth (the
	# owner's laptop: BE200, iwlwifi-gl-c0-fm-c0 in linux-firmware-intel) and laptop sound (SOF:
	# Meteor and Lunar Lake), so a laptop has its network and sound from the CD (2026-12-05)
	# And the rest of a laptop's or desktop's Wi-Fi and Bluetooth (Realtek rtw88/rtw89/rtlwifi,
	# MediaTek, Qualcomm ath10k/ath11k/ath12k, Broadcom), Realtek's LAN, NVIDIA's cards (nouveau)
	# and laptops' Cirrus amplifiers (the owner, 2026-12-09: "เพิ่มใน firmware เลย"). Keep
	# crates/phai-install's DESKTOP_FIRMWARE the same (its test reads this list).
	phai_firmware="linux-firmware-i915 linux-firmware-xe linux-firmware-amdgpu linux-firmware-radeon linux-firmware-nvidia
		linux-firmware-intel linux-firmware-rtl_nic linux-firmware-rtw88 linux-firmware-rtw89 linux-firmware-rtlwifi linux-firmware-rtl_bt
		linux-firmware-mediatek linux-firmware-ath10k linux-firmware-ath11k linux-firmware-ath12k linux-firmware-qca
		linux-firmware-brcm linux-firmware-cypress linux-firmware-cirrus sof-firmware"
	apks="$apks $phai_firmware alsa-ucm-conf syslinux intel-ucode amd-ucode"
	boot_addons="amd-ucode intel-ucode"
	initrd_ucode="/boot/amd-ucode.img /boot/intel-ucode.img"
}

# Alpine's build_section names its folder after every word it is given, so a long firmware list
# made a name over 255 bytes ("can't stat", 2026-12-09): the packages go by a variable instead,
# and the folder is named by the flavor and the checksum of the packages (id) alone.
build_phai_kernel() {
	build_kernel "$@" $phai_kernel_pkgs
}

# Only the firmware for screens, not the whole linux-firmware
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

build_phai_bootmsg() {
	mkdir -p "$DESTDIR"/boot/syslinux
	awk -v rel="$RELEASE" '
		function sp(n,  s) { s = ""; while (n-- > 0) s = s " "; return s }
		{ logo[NR] = $0; if (length($0) > lw) lw = length($0) }
		END {
			ver = "Phai Desktop " rel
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
	build_section phai_bootmsg $RELEASE $(checksum < "$PHAI_SRC"/overlay/etc/phai/logo.txt)
}

gen_volid() {
	printf "%s" "phai-desktop ${RELEASE%_rc*} $ARCH" | cut -c1-32
}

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

		LABEL $_f-recovery
			MENU LABEL ${title:-Linux} $_f (recovery)
			KERNEL /boot/vmlinuz-$_f
			INITRD $_initrd
			FDTDIR /boot/dtbs-$_f
			APPEND $initfs_cmdline $kernel_cmdline_back
		EOF
	done
}

grub_gen_config() {
	local _f _p _initrd
	# hidden: Esc or Shift in that second shows the menu (the way back)
	echo "set timeout_style=hidden"
	echo "set timeout=1"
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

		menuentry "${title:-Linux} $RELEASE (recovery)" {
			linux	/boot/vmlinuz-$_f $initfs_cmdline $kernel_cmdline_back
			initrd	$_initrd
		}
		EOF
	done
}
