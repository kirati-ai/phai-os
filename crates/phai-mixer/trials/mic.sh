#!/bin/sh
# mic.sh: in Linux (PERSON phai, 1000), as root, after `modprobe snd-aloop`: who may hear a microphone, one that gives nothing, one that gives a tone
cd /home/phai; R=/run/user/1000; run() { su phai -s /bin/sh -c "export XDG_RUNTIME_DIR=$R HOME=/home/phai; cd; $1"; }
cat > say.py <<'P'
import socket,sys
s=socket.socket(socket.AF_UNIX); s.connect("/run/user/1000/phai-mixer"); s.settimeout(2); s.sendall(sys.argv[1].encode()+b"\n"); print(s.recv(65536).decode()[:400].strip())
P
chmod 644 say.py
for D in phai.card0.mic0 phai.card1.mic0; do echo "== $D"; rm -f h.pcm
[ $D = phai.card1.mic0 ] && run "mpv --no-config --really-quiet --ao=alsa --audio-device=alsa/hw:1,1 t997.wav" &
run "parec -d $D --latency-msec=50 --rate=48000 --channels=2 --format=s16le > h.pcm & sleep 9; kill \$!" & sleep 3
I=$(run "phai-mixer status" | grep listens | awk '{print $1}'); run "phai-mixer status" | grep listens
run "python3 say.py '{\"do\":\"listen\",\"id\":$I,\"allow\":true}'"; python3 say.py "{\"do\":\"listen\",\"id\":$I,\"allow\":true}"; sleep 2; ls -l /proc/$(pidof phai-mixer)/fd | grep snd | cut -c60-; sleep 5; ls -l /proc/$(pidof phai-mixer)/fd | grep -c snd
python3 - <<'P'
import array,math,cmath
a=array.array("h",open("/home/phai/h.pcm","rb").read())[::2]; n=len(a); on=[i for i,v in enumerate(a) if abs(v)>100]
print(round(n/48000,3),"s heard")
if on:
    b=a[on[0]:on[-1]+1]; N=480; w=2*math.pi*997/48000; ph=[]
    for k in range(len(b)//N): ph.append(sum(b[k*N+i]*cmath.exp(-1j*w*(k*N+i)) for i in range(N))/N*2)
    br=[k for k in range(1,len(ph)) if abs(cmath.phase(ph[k]/ph[k-1]))>.15]; print("a tone from",round(on[0]/48000,3),"for",round(len(b)/48000,3),"s, level",round(sorted(map(abs,ph))[len(ph)//2]/32768,4),"places where it is broken",len(br),br[:8])
P
wait; done; tail -3 /home/phai/mixer.log
