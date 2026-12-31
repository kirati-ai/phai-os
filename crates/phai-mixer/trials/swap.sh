#!/bin/sh
# swap.sh mixer FILE | pipewire: in the trials' VM, for the person signed in: phai-mixer (the build FILE) in PipeWire's place, or
# PipeWire's three programs back, as phai-display starts them. PERSON=name,uid (somsri,1000), MIXER_SSH=port (4912)
P=${PERSON:-somsri,1000}; W=${P%,*}; U=${P#*,}
far() { timeout 40 ssh -p ${MIXER_SSH:-4912} -i ~/.ssh/alpine-phai_ed25519 -o IdentitiesOnly=yes -o BatchMode=yes -o ConnectTimeout=5 -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR root@127.0.0.1 "$@"; }
END='for n in wireplumber pipewire-pulse pipewire phai-mixer; do kill $(pidof $n) 2>/dev/null; done; sleep 1; rm -f /run/user/'$U'/pulse/native /run/user/'$U'/pipewire-0*'
case "$1" in
mixer) far "cat > /usr/local/bin/phai-mixer.new; chmod 755 /usr/local/bin/phai-mixer.new; $END; mv /usr/local/bin/phai-mixer.new /usr/local/bin/phai-mixer
setsid su $W -s /bin/sh -c 'XDG_RUNTIME_DIR=/run/user/$U HOME=/home/$W USER=$W PHAI_MIXER_SAY=1 exec phai-mixer' >/home/$W/mixer.log 2>&1 </dev/null & sleep 1; renice -n -11 -p \$(pidof phai-mixer) >/dev/null
su $W -s /bin/sh -c 'XDG_RUNTIME_DIR=/run/user/$U phai-mixer status'" < "$2" ;;
pipewire) far "$END; for p in pipewire wireplumber pipewire-pulse; do setsid su $W -s /bin/sh -c \"XDG_RUNTIME_DIR=/run/user/$U HOME=/home/$W USER=$W DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/$U/bus exec \$p\" >/dev/null 2>&1 </dev/null & sleep 1; done; sleep 2
for n in pipewire pipewire-pulse; do renice -n -11 -p \$(pidof \$n) >/dev/null; done; su $W -s /bin/sh -c 'XDG_RUNTIME_DIR=/run/user/$U wpctl get-volume @DEFAULT_AUDIO_SINK@'" </dev/null ;;
*) echo "swap.sh mixer FILE | pipewire" >&2; exit 2 ;;
esac
