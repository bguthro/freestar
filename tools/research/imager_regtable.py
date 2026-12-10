"""Read the imager's request tables out of the ELF data segment and compare them with the seestar-spec control catalog.
Usage: imager_regtable.py <zwoair_imager ELF> <decompiled dir (file names only)> <catalog/control>.
A table is a run of 8-byte entries (pointer to a method-name string, address of its handler). Only addresses, names and counts are
printed; no function body is read and no ZWO code is copied."""
import struct,sys,os,re,json
B=open(sys.argv[1],'rb').read(); D=sys.argv[2]; CAT=sys.argv[3]
e_phoff,=struct.unpack_from('<I',B,0x1c); phent,phnum=struct.unpack_from('<HH',B,0x2a)
segs=[struct.unpack_from('<8I',B,e_phoff+i*phent) for i in range(phnum)]
segs=[(s[1],s[2],s[4]) for s in segs if s[0]==1]
def rd(va,n):
    for o,v,f in segs:
        if v<=va<v+f: return B[o+va-v:o+va-v+n]
def cstr(va):
    b=rd(va,64)
    if not b: return None
    s=b.split(b'\0')[0]
    return s.decode() if s and re.fullmatch(rb'[A-Za-z_][A-Za-z0-9_]{2,60}',s) else None
fn={int(f[:8],16):f[9:-2] for f in os.listdir(D) if f.endswith('.c')}
pairs=[]
for o,v,f in segs[1:]:  # writable data segment
    for p in range(0,f-7,4):
        a,b=struct.unpack_from('<2I',B,o+p)
        if b in fn and (s:=cstr(a)): pairs.append((v+p,s,b))
runs=[];cur=[]
for pr in pairs:
    if cur and pr[0]==cur[-1][0]+8: cur.append(pr)
    else:
        if cur: runs.append(cur)
        cur=[pr]
if cur: runs.append(cur)
runs=[r for r in runs if len(r)>=3]
print("runs:",[(hex(r[0][0]),len(r)) for r in runs])
cat={p[:-5] for p in os.listdir(CAT+'/methods')}
big=max(runs,key=len); names={p[1] for p in big}
print("largest run",hex(big[0][0]),len(big),"entries; catalog",len(cat),"in both",len(cat&names),"catalog-only",sorted(cat-names),"table-only",sorted(names-cat))
for r in runs:
    if r is not big: print("small table", hex(r[0][0]), [(p[1], fn[p[2]][:40]) for p in r])
