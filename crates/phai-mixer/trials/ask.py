"""In the machine: ask.py shapes | latency MS | values: the sound server asked by hand over the PulseAudio protocol"""
import socket,struct,os,sys,time,select
P=os.environ["XDG_RUNTIME_DIR"]+"/pulse/native"; N=0xFFFFFFFF
L=lambda v:b"L"+struct.pack(">I",v&N); S=lambda s:b"N" if s is None else b"t"+s.encode()+b"\0"; T=lambda *v:b"".join(b"1" if x else b"0" for x in v)
spec=lambda f,c,r:b"a"+bytes([f,c])+struct.pack(">I",r); cmap=lambda m:b"m"+bytes([len(m)])+bytes(m); vol=lambda *v:b"v"+bytes([len(v)])+b"".join(struct.pack(">I",x) for x in v)
def props(p): return b"P"+b"".join(S(k)+L(len(v)+1)+b"x"+struct.pack(">I",len(v)+1)+v.encode()+b"\0" for k,v in p.items())+b"N"
def walk(b,full=False):
    i=0; o=[]
    while i<len(b):
        c=chr(b[i]); i+=1
        if c in "Ltx" or c in "BTURrVamvPNf01":
            pass
        if c=="L": v=struct.unpack(">I",b[i:i+4])[0]; i+=4
        elif c=="B": v=b[i]; i+=1
        elif c in "TURr": v=struct.unpack(">q",b[i:i+8])[0]; i+=8
        elif c=="V": v=struct.unpack(">I",b[i:i+4])[0]; i+=4
        elif c in "01": v=c=="1"; c="b"
        elif c=="N": v=None; c="t"
        elif c=="t": j=b.index(0,i); v=b[i:j].decode(); i=j+1
        elif c=="a": v=(b[i],b[i+1],struct.unpack(">I",b[i+2:i+6])[0]); i+=6
        elif c=="m": n=b[i]; v=tuple(b[i+1:i+1+n]); i+=1+n
        elif c=="v": n=b[i]; v=struct.unpack(f">{n}I",b[i+1:i+1+4*n]); i+=1+4*n
        elif c=="x": n=struct.unpack(">I",b[i:i+4])[0]; v=b[i+4:i+4+n]; i+=4+n
        elif c=="f": v="f"; o.append((c,v)); continue
        elif c=="P":
            v={}
            while b[i:i+1]==b"t":
                j=b.index(0,i+1); k=b[i+1:j].decode(); i=j+1; assert b[i:i+1]==b"L"; i+=5; assert b[i:i+1]==b"x"; n=struct.unpack(">I",b[i+1:i+5])[0]; v[k]=b[i+5:i+5+n-1].decode(errors="replace"); i+=5+n
            assert b[i:i+1]==b"N"; i+=1
        else: raise ValueError(f"letter {c!r} at {i-1}")
        o.append((c,v))
    return o
class C:
    def __init__(s,v):
        s.s=socket.socket(socket.AF_UNIX); s.s.connect(P); s.tag=0; s.v=v; s.got=[]
        r=s.ask(8,L(v)+b"x"+struct.pack(">I",256)+bytes(256)); s.server=r[0][1]&0xFFFF; s.ask(9,props({"application.name":"ask"}))
    def raw(s,ch,b): s.s.sendall(struct.pack(">5I",len(b),ch,0,0,0)+b)
    def read(s,n):
        b=b""
        while len(b)<n:
            d=s.s.recv(n-len(b))
            if not d: raise EOFError
            b+=d
        return b
    def one(s):
        h=struct.unpack(">5I",s.read(20)); return h[1],s.read(h[0])
    def ask(s,c,b=b""):
        s.tag+=1; s.raw(N,L(c)+L(s.tag)+b); t=s.tag
        while True:
            ch,p=s.one()
            if ch!=N: continue
            cc,tt=struct.unpack(">I",p[1:5])[0],struct.unpack(">I",p[6:10])[0]
            if tt==t: return ("ERROR",walk(p[10:])[0][1]) if cc==0 else walk(p[10:])
            s.got.append((cc,walk(p[10:])))
    def play(s,rate=48000,tlength=N,corked=False):
        b=spec(3,2,rate)+cmap([1,2])+L(N)+S(None)+L(N)+T(corked)+L(tlength)+L(N)+L(N)+L(0)+vol(65536,65536)+T(*[0]*7)+T(False,True)+props({"media.name":"asked"})
        if s.v>=14: b+=T(0,0)
        if s.v>=15: b+=T(0,0,0)
        if s.v>=17: b+=T(0)
        if s.v>=18: b+=T(0)
        if s.v>=21: b+=b"B\0"
        return s.ask(3,b)
    def record(s):
        b=spec(3,2,48000)+cmap([1,2])+L(N)+S("@DEFAULT_MONITOR@")+L(N)+T(1)+L(N)+T(*[0]*7)+T(0,1)+props({"media.name":"ears"})+L(N)
        if s.v>=14: b+=T(0)
        if s.v>=15: b+=T(0,0)
        if s.v>=22: b+=b"B\0"+vol(65536,65536)+T(0,0,0,0,0)
        return s.ask(5,b)
def said(r,full):
    if r and r[0]=="ERROR": return f"error {r[1]}"
    return " ".join(f"{c}={v!r}" for c,v in r) if full else "".join(c for c,_ in r)
if sys.argv[1] in("shapes","values"):
    full=sys.argv[1]=="values"
    for v in ([35] if full else [13,14,15,16,17,18,19,20,21,22,23,28,30,32,34,35]):
        c=C(v); print("version",v,"server",c.server)
        p=c.play(corked=True); print(" create",said(p,full)); ch,idx=p[0][1],p[1][1]
        r=c.record(); print(" record",said(r,full))
        si=c.ask(20); print(" server_info",said(si,full))
        sink=[x[1] for x in si if x[0]=="t"][4]
        q=[("sink",21,L(N)+S(sink)),("sink@",21,L(N)+S("@DEFAULT_SINK@")),("source",23,L(N)+S(sink+".monitor")),("sink_input",29,L(idx)),("client",27,L([x for x in c.ask(29,L(idx))][3][1])),
           ("latency",14,L(ch)+b"T"+bytes(8)),("stat",13,b""),("lookup",10,S(sink)),("no sink",21,L(N)+S("nowhere")),("no input",29,L(4242424)),("module",25,L(4242424)),("cork",41,L(ch)+T(0)),("flush",42,L(ch)),("trigger",43,L(ch)),("prebuf",60,L(ch)),("rate",74,L(ch)+L(44100)),
           ("bufattr",72,L(ch)+L(N)+L(19200)+L(N)+L(N)+T(1)+(T(0) if v>=14 else b"")),("name",46,L(ch)+S("x")),("input volume",37,L(idx)+vol(65536,65536)),("input mute",69,L(idx)+T(0)),("props",81,L(ch)+L(2)+props({"a":"b"})),("unprops",84,L(ch)+S("a")+S(None)),
           ("extension",87,L(N)+S("module-stream-restore")+L(0)),("samples",34,b""),("subscribe",35,L(0x2ff)),("drain",12,L(ch)),("delete",4,L(ch)),("delete again",4,L(ch)),("unknown",200,b"")]
        if r and r[0]!="ERROR": q.insert(0,("source_output",31,L(r[1][1])))
        for n,k,b in q: 
            if n=="drain": continue
            print(" "+n,said(c.ask(k,b),full))
elif sys.argv[1]=="latency":
    ms=int(sys.argv[2]); c=C(35); p=c.play(tlength=192*ms); ch=p[0][1]; print("asked",ms,"ms; given",[x[1] for x in p[3:7]],"configured",p[11][1]/1000 if p[11][0]=="U" else p[11])
    c.s.setblocking(True); want=p[2][1]; got=[]; end=time.time()+6; look=time.time()+1
    while time.time()<end:
        if want>0: c.raw(ch,bytes(want)); want=0
        c.got=[]
        if time.time()>look:
            r=c.ask(14,L(ch)+b"T"+bytes(8)); got.append((r[0][1]/1000,(r[5+0][1]-0 if False else r[5][1]-r[6][1])/192.0)); look+=.05
        for k,b in c.got:
            if k==61: want+=b[1][1]
        c.got=[]
        while select.select([c.s],[],[],.005)[0]:
            _,q=c.one(); k=struct.unpack(">I",q[1:5])[0]
            if k==61: want+=walk(q[10:])[1][1]
            if want: break
    a=sorted(x for x,_ in got); b=sorted(x+y for x,y in got); m=len(a)//2
    print(f"server's part median {a[m]:.1f} ms (min {a[0]:.1f}, max {a[-1]:.1f}); with what waits in the server median {b[m]:.1f} ms (min {b[0]:.1f}, max {b[-1]:.1f}), {len(a)} looks")
