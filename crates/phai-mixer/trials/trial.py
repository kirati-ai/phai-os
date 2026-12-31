"""trial.py NAME.wav SERVERS [only..]: the same trials on whichever sound server runs in the VM; SERVERS: names whose CPU and memory are read"""
import os,subprocess,sys,time,numpy as np,json
from pathlib import Path
B=Path(os.environ.get("MIXER_RUN") or Path(__file__).resolve().parents[3]/"target/mixer-run"); B.mkdir(parents=True,exist_ok=True); HERE=Path(__file__).resolve().parent
wav=B/sys.argv[1]; names=sys.argv[2].split(","); only=sys.argv[3:]
SSH=["ssh","-p",os.environ.get("MIXER_SSH","4912"),"-i",str(Path.home()/".ssh/alpine-phai_ed25519"),"-o","IdentitiesOnly=yes","-o","BatchMode=yes","-o","ConnectTimeout=5","-o","StrictHostKeyChecking=no","-o","UserKnownHostsFile=/dev/null","-o","LogLevel=ERROR","root@127.0.0.1"]
WHO,UID=os.environ.get("PERSON","somsri,1000").split(",")
def far(c,data=None,t=90):
    try: r=subprocess.run(SSH+[c],capture_output=True,timeout=t,input=data,stdin=None if data is not None else subprocess.DEVNULL)
    except subprocess.TimeoutExpired: return "NO ANSWER"
    return (r.stdout+r.stderr).decode(errors="replace").strip()
def put(n): far(f"cat > /home/{WHO}/{n}; chmod 644 /home/{WHO}/{n}",(HERE/n if (HERE/n).exists() else B/n).read_bytes())
def them(c,t=90): return far(f"cat > /tmp/t.sh; su {WHO} -s /bin/sh -c 'export XDG_RUNTIME_DIR=/run/user/{UID} HOME=/home/{WHO} WAYLAND_DISPLAY=wayland-0 LC_ALL=C.UTF-8; cd; sh /tmp/t.sh' 2>&1",c.encode(),t)
def data():
    b=wav.read_bytes(); i=b.find(b"data")+8; b=b[i:len(b)-(len(b)-i)%4]; return np.frombuffer(b,"<i2").reshape(-1,2).astype(float)/32768
def pos(): return max(0,(wav.stat().st_size-44)//4)
def settle():
    a=pos(); n=0
    while n<3:
        time.sleep(1); b=pos(); n=n+1 if a==b else 0; a=b
    return a
def usage():
    o=far("for n in "+" ".join(names)+"; do for p in $(pidof $n); do echo $n $(cat /proc/$p/stat | sed 's/.*) //' | cut -d' ' -f12,13) $(grep VmRSS /proc/$p/status | tr -dc 0-9); done; done; cat /proc/uptime")
    l=o.splitlines(); up=float(l[-1].split()[0]); return up,{x.split()[0]:(int(x.split()[1])+int(x.split()[2]),int(x.split()[3])) for x in l[:-1] if len(x.split())==4}
def tone(x,f0,rate=48000):
    """frequency, level (peak), what is not the tone (dB), breaks, silent holes"""
    x=np.asarray(x); on=np.where(np.abs(x)>.003)[0]
    if len(on)<4800: return "silent"
    a,b=on[0],on[-1]+1; secs=(b-a)/rate; y=x[a:b]
    N=480; m=len(y)//N; t=np.arange(m*N)/rate
    z=(y[:m*N]*np.exp(-2j*np.pi*f0*t)).reshape(m,N).mean(1)*2 if (f0*N/rate)%1<1e-9 else None
    w=np.hanning(N); w/=w.sum(); z=((y[:m*N]*np.exp(-2j*np.pi*f0*t)).reshape(m,N)*w).sum(1)*2
    ph=np.unwrap(np.angle(z)); d=np.diff(ph); med=np.median(d); f=f0+med/(2*np.pi)*rate/N
    amp=np.abs(z); lev=np.median(amp)
    k=np.arange(3,m-3); breaks=int(((np.abs(d-med)[3:-3]>.15)).sum()); dips=int((np.abs(amp[3:-3]-lev)>.1*lev).sum())
    # noise in good second-long pieces
    tt=np.arange(len(y))/rate; res=[]
    for s in range(rate//4,len(y)-rate//2,rate//2):
        q=y[s:s+rate//2]; A=np.stack([np.cos(2*np.pi*f*tt[s:s+rate//2]),np.sin(2*np.pi*f*tt[s:s+rate//2])],1); c,*_=np.linalg.lstsq(A,q,rcond=None); r=q-A@c; res.append(10*np.log10((r**2).mean()/(q**2).mean()+1e-15))
    zr=np.abs(y)<1/32768*.6; holes=0; run=0; longest=0
    for v in np.split(zr,np.where(np.diff(zr))[0]+1):
        if v[0] and len(v)>96: holes+=1; longest=max(longest,len(v))
    return f"{f:.3f} Hz  peak {lev:.4f}  {secs:.3f} s  noise median {np.median(res):.1f} worst {max(res):.1f} dB  breaks {breaks} dips {dips}  holes {holes} (longest {longest/48:.1f} ms)"
def trial(n,cmd,f0=None,f1=None,wait=90):
    if only and n not in only: return None
    a=settle(); u0=usage(); t0=time.time(); o=them(cmd,wait); u1=usage(); b=settle(); x=data()[a:b]
    print(f"== {n}: {len(x)/48000:.2f} s recorded, the command took {time.time()-t0:.1f} s"+(": "+o[-300:] if o else ""))
    el=u1[0]-u0[0]; print("   server CPU "+", ".join(f"{k} {(u1[1][k][0]-u0[1].get(k,(0,0))[0])/el:.2f} % rss {u1[1][k][1]} kB" for k in u1[1]))
    if len(x) and f0: print("   left  "+str(tone(x[:,0],f0)))
    if len(x) and (f1 or f0): print("   right "+str(tone(x[:,1],f1 or f0)))
    sys.stdout.flush(); return x
def chime(x):
    o=np.frombuffer((B/"orig.raw").read_bytes(),"<i2").reshape(-1,2).astype(float)/32768
    a=x[:,0]; n=1<<int(np.ceil(np.log2(len(a)+len(o)))); y=o[:,0]
    c=np.fft.irfft(np.fft.rfft(a,n)*np.conj(np.fft.rfft(y,n)),n); k=int(c.argmax())
    k=k-n if k>n//2 else k; s=max(k,0); m=min(len(a)-s,len(y)); p,q=a[s:s+m],y[s-k:s-k+m]; g=(p@q)/(q@q); r=p-g*q
    print(f"   the chime: whole {m/len(y)*100:.1f} %, gain {g:.4f}, difference {10*np.log10((r**2).mean()/(p**2).mean()+1e-15):.1f} dB")
def V(p): return f"phai-mixer volume {p}" if "phai-mixer" in names else f"wpctl set-volume @DEFAULT_AUDIO_SINK@ {p}%"
def M(on): return f"phai-mixer mute {'on' if on else 'off'}" if "phai-mixer" in names else f"wpctl set-mute @DEFAULT_AUDIO_SINK@ {on}"
def parts(x):
    """levels one after another (each kept 0.3 s and more), and the sharpest corner beside a pure 660 Hz tone's own"""
    N=480; m=len(x)//N; e=np.abs(x[:m*N]).reshape(m,N).max(1); out=[]; i=0
    while i<m:
        j=i
        while j<m and abs(e[j]-e[i])<=.03*max(e[i],1e-3): j+=1
        if j-i>=30: out.append(f"{e[i]:.4f} for {(j-i)/100:.2f} s")
        i=max(j,i+1)
    w=2*np.pi*660/48000; r=np.abs(x[2:]-2*np.cos(w)*x[1:-1]+x[:-2]); print("   levels: "+", ".join(out)); print(f"   the sharpest corner {r.max():.5f} (a click at 0.3 is 0.3)")
if __name__=="__main__":
    for f in ("t997.wav","t997_44.wav","left440.wav","right1500.wav","full.wav","full500.wav","t12k_44.wav","long.wav"):
        if far(f"wc -c < /home/{WHO}/{f} 2>/dev/null")!=str((B/f).stat().st_size): put(f)
    if not (B/"orig.raw").exists():
        far("cp /usr/share/sounds/phai/login.wav /tmp/l; chmod 644 /tmp/l"); r=subprocess.run(SSH+["cat /tmp/l"],capture_output=True,stdin=subprocess.DEVNULL).stdout; (B/"orig.raw").write_bytes(r[r.find(b"data")+8:])
    P="pacat -p --latency-msec=100 --file-format=wav"
    x=trial("chime","phai-sound play login"); 
    if x is not None and len(x): chime(x)
    trial("pacat 48k",f"{P} t997.wav",997)
    trial("pacat 44k1",f"{P} t997_44.wav",997)
    trial("pacat 12 kHz of 44k1",f"{P} t12k_44.wav",12000)
    trial("mpv",f"mpv --no-config --really-quiet --ao=pulse t997_44.wav",997)
    trial("two at once",f"{P} left440.wav & mpv --no-config --really-quiet --ao=pulse right1500.wav; wait",440,1500)
    x=trial("over full",f"{P} full.wav & {P} full500.wav; wait")
    if x is not None and len(x): print(f"   most {np.abs(x).max():.4f}, samples at the very top {(np.abs(x)>=.9999).sum()}")
    x=trial("volume",f"{P} long.wav & A=$!; sleep 3; {V(50)}; sleep 3; {M(1)}; sleep 2; {M(0)}; sleep 2; {V(100)}; sleep 3; kill $A; wait")
    if x is not None and len(x): parts(x[:,0])
    put("page.html"); put("user.js")
    trial("phai-music","phai-music left440.wav & A=$!; sleep 15; kill $A; wait",440,440)
    trial("firefox","rm -rf ff; mkdir ff; cp user.js ff/; firefox-esr --no-remote --profile ff file:///home/{WHO}/page.html 2>/dev/null & A=$!; for i in $(seq 1 60); do sleep 1; pactl list short sink-inputs | grep -q . && break; done; sleep 10; kill $A; wait".replace("{WHO}",WHO),440,440)
    x=trial("one killed",f"{P} left440.wav & A=$!; {P} right1500.wav & sleep 3; kill -9 $A; wait",440,1500)
    trial("minute",f"{P} long.wav",660,wait=100)
    if "hostile" in only:
        put("hostile.py"); trial("hostile",f"(sleep 2; python3 hostile.py 40) & {P} long.wav & A=$!; sleep 45; kill $A; wait; phai-mixer status",660,wait=100)
