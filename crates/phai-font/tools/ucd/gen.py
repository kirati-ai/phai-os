import sys
def load(n):
    r=[]
    for l in open(f"out/{n}.txt"):
        a,b=l.split(); r.append((int(a,16),b))
    return r
def at(runs):
    # expand to function via boundary list
    import bisect
    starts=[s for s,_ in runs]; vals=[v for _,v in runs]
    return lambda c: vals[bisect.bisect_right(starts,c)-1], starts
LB=["XX","AI","AK","AL","AP","AS","B2","BA","BB","BK","CB","CJ","CL","CM","CP","CR","EB","EM","EX","GL","H2","H3","HH","HL","HY","ID","IN","IS","JL","JT","JV","LF","NL","NS","NU","OP","PO","PR","QU","RI","SA","SG","SP","SY","VF","VI","WJ","ZW","ZWJ"]
GCB=["XX","CN","CR","EX","L","LF","LV","LVT","PP","RI","SM","T","V","ZWJ"]
lb=load("lb"); gcb=load("gcb")
out=[]
out.append("// Generated from Unicode 18's character database (Unicode License V3, ucd-LICENSE.txt) by the\n// one-off reader described in src/ucd.rs; not edited by hand.\n")
def table(name, runs, names):
    out.append(f"pub(crate) static {name}_START: [u32; {len(runs)}] = [" + ",".join(str(s) for s,_ in runs) + "];\n")
    out.append(f"pub(crate) static {name}_VAL: [u8; {len(runs)}] = [" + ",".join(str(names.index(v)) for _,v in runs) + "];\n")
table("LB", lb, LB)
table("GCB", gcb, GCB)
# flags
srcs={n:load(n) for n in ["ea","gc","ep","incb","di"]}
fs={n:at(r) for n,r in srcs.items()}
bounds=sorted(set(s for f in fs.values() for s in f[1]))
def flags(c):
    v=0
    if fs["ea"][0](c) in ("F","W","H"): v|=1
    g=fs["gc"][0](c)
    if g=="Pi": v|=2
    if g=="Pf": v|=4
    if g=="Cn": v|=8
    if fs["ep"][0](c)=="1": v|=16
    i=fs["incb"][0](c)
    if i=="Consonant": v|=32
    if i=="Extend": v|=64
    if i=="Linker": v|=128
    if fs["di"][0](c)=="1": v|=256
    if g in ("Mn","Me"): v|=512
    if g=="Mc": v|=1024
    if g=="Zs": v|=2048
    return v
fr=[]
for b in bounds:
    v=flags(b)
    if not fr or fr[-1][1]!=v: fr.append((b,v))
out.append(f"pub(crate) static FLAGS_START: [u32; {len(fr)}] = [" + ",".join(str(s) for s,_ in fr) + "];\n")
out.append(f"pub(crate) static FLAGS_VAL: [u16; {len(fr)}] = [" + ",".join(str(v) for _,v in fr) + "];\n")
sc=load("sc"); names=sorted(set(v for _,v in sc))
out.append(f"pub(crate) static SCRIPT_NAMES: [&[u8; 4]; {len(names)}] = [" + ",".join('b"%s"'%n for n in names) + "];\n")
out.append(f"pub(crate) static SCRIPT_START: [u32; {len(sc)}] = [" + ",".join(str(s) for s,_ in sc) + "];\n")
out.append(f"pub(crate) static SCRIPT_VAL: [u8; {len(sc)}] = [" + ",".join(str(names.index(v)) for _,v in sc) + "];\n")
mir=load("mir")
out.append(f"pub(crate) static MIRROR: [(u32, u32); {len(mir)}] = [" + ",".join("(%d,%d)"%(a,int(b,16)) for a,b in mir) + "];\n")
ccc=load("ccc")
out.append(f"pub(crate) static CCC_START: [u32; {len(ccc)}] = [" + ",".join(str(s) for s,_ in ccc) + "];\n")
out.append(f"pub(crate) static CCC_VAL: [u8; {len(ccc)}] = [" + ",".join(v for _,v in ccc) + "];\n")
dec=[l.split() for l in open("out/dec.txt")]
out.append(f"pub(crate) static DECOMPOSE: [(u32, u32, u32); {len(dec)}] = [" + ",".join("(%d,%d,%d)"%(int(c,16),int(a,16),int(b,16)) for c,a,b,_ in dec) + "];\n")
comp=sorted((int(a,16),int(b,16),int(c,16)) for c,a,b,f in dec if f=="1")
out.append(f"pub(crate) static COMPOSE: [(u32, u32, u32); {len(comp)}] = [" + ",".join("(%d,%d,%d)"%x for x in comp) + "];\n")
open(sys.argv[1],"w",newline="\n").write("".join(out))
print(len(lb),len(gcb),len(fr),len(sc),len(mir),len(names),len(ccc),len(dec),len(comp))
