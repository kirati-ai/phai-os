import sys, os
from PIL import Image
raw, name = sys.argv[1], sys.argv[2]
w,h=1920,1080; size=w*h*4; n=os.path.getsize(raw)//size
f=open(raw,'rb')
def frame(i):
    f.seek(i*size); return Image.frombuffer('RGBA',(w,h),f.read(size),'raw','BGRA',0,1).convert('RGB')
L=20; body=[]
for i in range(n-L):
    im=frame(i)
    if i<L: im=Image.blend(frame(n-L+i),im,(i+1)/(L+1))
    body.append(im)
body[0].save(f'public/shots/grove-{name}-still.webp','WEBP',quality=82)
body[0].save(f'public/shots/grove-{name}.webp','WEBP',save_all=True,append_images=body[1:],duration=50,loop=0,quality=55,method=4)
print(name, os.path.getsize(f'public/shots/grove-{name}.webp'), os.path.getsize(f'public/shots/grove-{name}-still.webp'))
