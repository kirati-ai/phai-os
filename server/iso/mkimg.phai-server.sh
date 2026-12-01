# mkimage profile for Phai Server (Phai OS, server edition): Alpine with
# Phai's own parts, every package on the CD so it boots without internet.
# build-iso.sh copies this file next to Alpine's mkimage.sh.
# Phai Suite's mkimg.phai.sh was the model; this one has no web stack and no
# graphics (stage 1 of server/docs/blueprint-stage1.md).

profile_phai_server() {
	profile_standard
	kernel_flavors="lts"
	kernel_addons=
	case "$ARCH" in
	arm*|aarch64)
		kernel_cmdline="console=tty0 console=ttyAMA0"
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
	syslinux_timeout=30
	phai_bootmsg=yes

	# Reached from other machines, the right time, a closed firewall
	apks="$apks dhcpcd ifupdown-ng openssh chrony nftables nftables-openrc tzdata lsblk"
	# What installing to a hard disk offline will need (stage 2)
	apks="$apks linux-lts linux-firmware-none mkinitfs
		grub grub-efi efibootmgr dosfstools"
	# Hardware support for real mini PCs (LAN and graphics)
	phai_firmware="linux-firmware-rtl_nic
		linux-firmware-i915 linux-firmware-xe
		linux-firmware-amdgpu linux-firmware-radeon"
	apks="$apks $phai_firmware"
	# syslinux and grub-bios exist only on x86, for legacy BIOS boot,
	# plus CPU microcode updates for Intel/AMD
	case "$ARCH" in
	x86|x86_64)
		apks="$apks syslinux grub-bios intel-ucode amd-ucode"
		boot_addons="amd-ucode intel-ucode"
		initrd_ucode="/boot/amd-ucode.img /boot/intel-ucode.img"
		;;
	esac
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
		local id=$( (echo "$initfs_features::$_hostkeys" ; apk fetch --root "$APKROOT" --simulate alpine-base $_pkgs | sort) | checksum)
		build_section kernel $ARCH $_f $id $_pkgs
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
	done
}

# Same as mkimg.base.sh, but with a named menu entry and a 3 second wait (UEFI)
grub_gen_config() {
	local _f _p _initrd
	echo "set timeout=3"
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
	done
}
