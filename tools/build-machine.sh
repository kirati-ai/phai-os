# The Alpine machine the CDs are put together on, read (`.`) by desktop/tools/iso-build.sh, server/tools/iso-build.sh,
# desktop/tools/display-gpu.sh and tools/iso-build-all.sh. Any Alpine Linux 3.24 (x86_64) reached by SSH as root will
# do: a PC, a VM or a rented server, with a network and about 10 GB free.
#
#   PHAI_BUILD_HOST=ADDRESS   that machine; it is only used, never started or powered off
#   PHAI_BUILD_PORT=22        its SSH port
#   PHAI_BUILD_KEY=FILE       the SSH key it lets in (its .pub beside it goes on a TEST CD)
#
# Without PHAI_BUILD_HOST: the team's own machine in QEMU (desktop/tools/qemu-build.sh), started and powered off by
# the build; BUILD_VM=virtualbox is Alpine-Phai itself.
#
# Sets KEY, HOST, PORT, OPTS, SSH, VM and BUILD_VM (host, qemu or virtualbox); `machine_help` says how to get one.
if [ -n "${PHAI_BUILD_HOST:-}" ]; then
	BUILD_VM=host HOST=$PHAI_BUILD_HOST PORT=${PHAI_BUILD_PORT:-22} VM="the build machine $PHAI_BUILD_HOST"
	KEY=${PHAI_BUILD_KEY:-$HOME/.ssh/id_ed25519}
	# a machine of the person's own: its host key is learnt the first time and must be the same after
	OPTS="-o StrictHostKeyChecking=accept-new"
else
	BUILD_VM=${BUILD_VM:-qemu} HOST=127.0.0.1 KEY="$HOME/.ssh/alpine-phai_ed25519"
	if [ "$BUILD_VM" = qemu ]; then
		VM="the QEMU build machine" PORT=2227
		OPTS="-o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR"
	else
		VM=Alpine-Phai PORT=2222 OPTS=
	fi
fi
SSH="ssh -i $KEY -p $PORT -o ConnectTimeout=5 -o BatchMode=yes $OPTS root@$HOST"

machine_help() {
	echo "The CDs are put together on an Alpine Linux 3.24 (x86_64) machine: any PC, VM or server."
	echo "Install Alpine there (setup-alpine), let this computer's SSH key in as root, then:"
	echo "  PHAI_BUILD_HOST=ADDRESS PHAI_BUILD_KEY=~/.ssh/id_ed25519 sh tools/iso-build-all.sh"
	echo "(README.md, building from source)"
}

# Stops the build early, before anything is compiled, when there is no machine to finish it on
machine_ready() {
	case "$BUILD_VM" in
	host)
		$SSH true || { echo "$VM does not let this computer in by SSH as root (port $PORT, key $KEY)" >&2; return 1; }
		has=$($SSH 'cat /etc/alpine-release; apk --print-arch' | tr '\n' ' ')
		case "$has" in
		3.24.*" x86_64 "*) ;;
		*) echo "$VM is not Alpine 3.24 x86_64 but: $has" >&2; return 1 ;;
		esac
		;;
	qemu)
		[ -f "${PHAI_BUILD_DISK:-$HOME/qemu/phai-build.qcow2}" ] || $SSH true 2> /dev/null || { machine_help >&2; return 1; }
		;;
	esac
}
