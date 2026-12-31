"""In the machine: hostile.py SECONDS: many programs that send anything at all, that never read, and that die, beside whatever plays"""
import os,socket,struct,random,time,sys
P=os.environ["XDG_RUNTIME_DIR"]+"/pulse/native"; C=os.environ["XDG_RUNTIME_DIR"]+"/phai-mixer"; N=0xFFFFFFFF; random.seed(5)
L=lambda v:b"L"+struct.pack(">I",v&N)
def cmd(c,t,b=b""): p=L(c)+L(t)+b; return struct.pack(">5I",len(p),N,0,0,0)+p
def join(v=35):
    s=socket.socket(socket.AF_UNIX); s.settimeout(1); s.connect(P); s.sendall(cmd(8,1,L(v)+b"x"+struct.pack(">I",256)+bytes(256))); s.recv(100); return s
end=time.time()+float(sys.argv[1]); n=[0]*6; deaf=[]; most=0
while time.time()<end:
    k=random.randrange(6)
    try:
        if k==0: s=socket.socket(socket.AF_UNIX); s.settimeout(1); s.connect(P); s.sendall(os.urandom(random.randrange(1,5000))); s.close()
        elif k==1:
            s=join(random.randrange(13,40))
            for _ in range(20): s.sendall(cmd(random.randrange(110),2,os.urandom(random.randrange(60))))
            s.close()
        elif k==2: s=join(); s.sendall(struct.pack(">5I",random.choice([0,N,1<<31,1<<20,200000]),random.choice([N,0,5]),0,0,random.choice([0,1,1<<31]))+os.urandom(3000)); s.close()
        elif k==3 and len(deaf)<8:
            s=join(); s.setblocking(False); deaf.append(s)
        elif k==4:
            s=socket.socket(socket.AF_UNIX); s.settimeout(1); s.connect(C); s.sendall(random.choice([b"{}\n",b"\xff\xfe\n",b'{"do":"state"}\n',b"["*3000+b"\n",b"x"*9000,os.urandom(500)])); s.close()
        elif k==5:
            a=[]
            for _ in range(80): s=socket.socket(socket.AF_UNIX); s.settimeout(1); s.connect(P); a.append(s)
            most=max(most,len(a)); [s.close() for s in a]
        n[k]+=1
    except OSError: pass
    for s in list(deaf):
        try:
            for _ in range(50): s.send(cmd(22,3))
        except BlockingIOError: pass
        except OSError: deaf.remove(s)
print("goes of each kind",n,"deaf ones held at the end",len(deaf))
