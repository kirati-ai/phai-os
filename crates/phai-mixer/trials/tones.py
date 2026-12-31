"""tones.py: the trials' tones, made in target/mixer-run (MIXER_RUN)"""
import os
from pathlib import Path
B=Path(os.environ.get("MIXER_RUN") or Path(__file__).resolve().parents[3]/"target/mixer-run"); B.mkdir(parents=True,exist_ok=True); os.chdir(B)
import numpy as np,wave
def w(name,rate,x):
    x=np.asarray(x); 
    if x.ndim==1: x=np.stack([x,x],1)
    with wave.open(name,'wb') as f:
        f.setnchannels(2); f.setsampwidth(2); f.setframerate(rate); f.writeframes((np.clip(np.round(x*32768),-32768,32767)).astype('<i2').tobytes())
def tone(hz,secs,rate,a): return a*np.sin(2*np.pi*hz*np.arange(int(secs*rate))/rate)
z=lambda s,r: np.zeros(int(s*r))
w('t997.wav',48000,tone(997,10,48000,.5))
w('t997_44.wav',44100,tone(997,10,44100,.5))
l=tone(440,8,48000,.4); w('left440.wav',48000,np.stack([l,0*l],1))
r=tone(1500,8,48000,.4); w('right1500.wav',48000,np.stack([0*r,r],1))
w('full.wav',48000,tone(300,5,48000,.95))
w('t12k_44.wav',44100,tone(12000,5,44100,.5))
w('long.wav',48000,tone(660,60,48000,.3))
w("full500.wav",48000,tone(500,5,48000,.95))
