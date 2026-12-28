"""Indexed mesh cases. OBJ conversion here is test input preparation only."""
from pathlib import Path
import os
import random
import struct
import sys

def dump(vertices, faces):
    def bits(v):
        return format(struct.unpack("<I",struct.pack("<f",v))[0],"x")
    print(len(vertices),len(faces),*(bits(v) for p in vertices for v in p),*(i for f in faces for i in f))

dump([],[])
dump([(1,0,0),(0,0,0),(2,0,0),(0,0,0)],[(0,1,2),(0,1,3)])
dump([(0,0,0),(1,0,0),(0,1,0),(0,0,1),(0,0,-1)],[(0,1,2),(1,0,3),(1,0,4)])
rng=random.Random(int(os.environ.get("ORCA_SEED", 255)))
for i in range(2000):
    n=rng.randrange(3,31)
    pts=[tuple(rng.uniform(-100,100) for _ in range(3)) for _ in range(n)]
    pts.extend(rng.choices(pts,k=3))
    faces=[rng.choices(range(n+3),k=3) for _ in range(rng.randrange(1,25))]
    dump(pts,faces)
for path in sorted((Path(sys.argv[1])/"tests/data").glob("*.obj")):
    vertices=[]
    faces=[]
    for line in path.read_bytes().splitlines():
        fields=line.split()
        if fields[:1]==[b"v"]:
            vertices.append(tuple(map(float,fields[1:4])))
        if fields[:1]==[b"f"]:
            ids=[int(t.split(b"/")[0]) for t in fields[1:]]
            ids=[i-1 if i>0 else i+len(vertices) for i in ids]
            for i in range(2,len(ids)):
                faces.append((ids[0],ids[i-1],ids[i]))
    if faces:
        assert all(0<=j<len(vertices) for f in faces for j in f)
        dump(vertices,faces)
