"""In the machine: pipe.py: an output that is a pipe, as phai-sound's Bluetooth way makes it; what comes out of it is checked"""
import os,subprocess,time,sys,select
R=os.environ["XDG_RUNTIME_DIR"]; F=R+"/phai-bluetooth.pcm"
def run(*a): return subprocess.run(a,capture_output=True,text=True)
m=run("pactl","load-module","module-pipe-sink","sink_name=phai_bluetooth",f"file={F}","format=s16le","rate=44100","channels=2",'sink_properties=device.description="ลำโพงครัว"'); print("module",m.stdout.strip(),m.stderr.strip())
f=os.open(F,os.O_RDONLY|os.O_NONBLOCK); print(run("pactl","set-default-sink","phai_bluetooth").stderr,run("pactl","list","short","sinks").stdout)
p=subprocess.Popen(["pacat","-p","--file-format=wav","t997.wav"]); out=bytearray(); t0=time.time(); end=None; big=0; last=time.time()
while time.time()-t0<16:
    select.select([f],[],[],.01)
    try: b=os.read(f,65536)
    except BlockingIOError: b=b""
    if b: big=max(big,time.time()-last); last=time.time(); out+=b
    else: time.sleep(.002)
    if p.poll() is not None and end is None: end=time.time()
    if end and time.time()-end>1: break
print(f"pacat {p.returncode}, took {end-t0 if end else 0:.2f} s; {len(out)/4/44100:.3f} s came out, longest wait between pieces {big*1000:.0f} ms")
open("pipe.raw","wb").write(out); print("unload",run("pactl","unload-module",m.stdout.strip()).returncode, "the file is there still:",os.path.exists(F)); print(run("pactl","get-default-sink").stdout)
