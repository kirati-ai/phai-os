# How long after a key its letter is on the screen, in a program of a Phai machine run by qemu-vm.sh
# (Windows, QEMU's QMP; needs Pillow and numpy). Firefox open, its address bar inside the box X0 Y0 X1 Y1:
#   python desktop/tools/typing-lag.py QMP_PORT NAME 266 114 880 142 [WORD]
# A letter counts when the right end of the words moves by 4 pixels: one Firefox had already filled in by
# itself ("mo" of mozilla.org) moves nothing and shows as the limit, 4000 ms.
import os,tempfile
import socket,json,time,sys,io
from PIL import Image,ImageChops
class Q:
    def __init__(s,port):
        s.k=socket.create_connection(('127.0.0.1',port),20); s.f=s.k.makefile('r'); s.f.readline(); s.c('qmp_capabilities')
    def c(s,x,**a):
        s.k.sendall((json.dumps({'execute':x,'arguments':a})+'\n').encode())
        while 1:
            r=json.loads(s.f.readline())
            if 'return' in r or 'error' in r:
                if 'error' in r: raise SystemExit(r)
                return r['return']
    def hold(s,keys,down): s.c('input-send-event',events=[{'type':'key','data':{'down':down,'key':{'type':'qcode','data':k}}} for k in keys])
    def key(s,*ks): s.hold(ks,True); time.sleep(.03); s.hold(ks[::-1],False)
    def text(s,t,gap=.12):
        m={'.':'dot','-':'minus',' ':'spc','/':'slash'}
        for ch in t: s.key(m.get(ch,ch)); time.sleep(gap)
    def click(s,x,y,w=1280,h=800):
        s.c('input-send-event',events=[{'type':'abs','data':{'axis':'x','value':int(x*32767/w)}},{'type':'abs','data':{'axis':'y','value':int(y*32767/h)}}]); time.sleep(.2)
        for d in(True,False): s.c('input-send-event',events=[{'type':'btn','data':{'down':d,'button':'left'}}]); time.sleep(.05)
    def shot(s,name='probe.ppm'):
        s.c('screendump',filename=os.path.join(tempfile.gettempdir(),name).replace('\\','/')); return Image.open(os.path.join(tempfile.gettempdir(),name).replace('\\','/')).convert('RGB').copy()
    def png(s,name): s.shot().save(name+'.png')
import numpy as np
name=sys.argv[2]; box=tuple(map(int,sys.argv[3:7])); word=sys.argv[7] if len(sys.argv)>7 else 'monraknetphaosdrum'
q=Q(int(sys.argv[1]))
def ext():
    a=np.asarray(q.shot().crop(box)).astype(int); bg=np.median(a.reshape(-1,3),axis=0)
    ink=(np.abs(a-bg).sum(2)>90).sum(0)>0; w=np.where(ink)[0]; return int(w[-1]) if len(w) else 0
q.key('ctrl','l'); time.sleep(1); q.key('delete'); time.sleep(2)
out=[]
for ch in word:
    a=ext(); t=time.time(); q.key(ch)
    while time.time()-t<4:
        b=ext()
        if abs(b-a)>=4: break
    out.append(round((time.time()-t)*1000)); time.sleep(.7)
s=sorted(out); print(name,'median',s[len(s)//2],'max',s[-1],'all',out)
