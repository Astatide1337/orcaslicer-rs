"""Run in the oracle workspace after generating indexed and repaired STL cases."""
import os
import random
import struct
from pathlib import Path

def decode(token):
    return struct.unpack('<f',struct.pack('<I',int(token,16)))[0]

def emit(vertices,indices,mode,planes):
    print(len(vertices)//3,len(indices)//3,len(planes),mode,*vertices,*indices,*planes)

def sample(vertices,indices,mode):
    heights=sorted(set(vertices[2::3]))
    zs=set(heights[::max(1,len(heights)//12)]+[heights[-1]])
    lo,hi=heights[0],heights[-1]
    zs.update(lo+(hi-lo)*i/15 for i in range(1,15))
    emit(vertices,indices,mode,sorted(zs))

rng=random.Random(int(os.environ.get("ORCA_SEED", 255)))
for i in range(160):
    vertices=[rng.uniform(-20,20) for _ in range(12)]
    indices=[0,2,1,0,1,3,0,3,2,3,1,2]
    sample(vertices,indices,i%8)
    emit(vertices,indices,i%8,[vertices[2]])
for i,line in enumerate(Path("input").open()):
    if i<2003: continue
    n,m,*fields=line.split()
    v=list(map(decode,fields[:3*int(n)]))
    f=fields[3*int(n):]
    sample(v,f,0)
    if i in (2003,2013,2023):
        for mode in (1,2,3): sample(v,f,mode)
for line in list(Path("stlexp").open())[:12]:
    if line.startswith("error"):continue
    _,_,_,n,m,*fields=line.split()
    sample(list(map(decode,fields[:3*int(n)])),fields[3*int(n):-1],0)
