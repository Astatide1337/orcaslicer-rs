import random
import math
import os
from pathlib import Path
r = random.Random(8201)
for i in range(3000):
    n = 4 + i % 32
    print(n, *(r.uniform(-100,100) for _ in range(n*3)))
for i in range(2000):
    x,y,z=[r.randint(1,100) for _ in range(3)]
    p=[(a,b,c) for a in [0,x] for b in [0,y] for c in [0,z]]
    r.shuffle(p)
    print(8, *(v for pt in p for v in pt))
r=random.Random(91812)
for i in range(500):
    n=r.randrange(50,300)
    print(n, *(r.uniform(-100,100) for _ in range(n*3)))
for i in range(500):
    n=r.randrange(3,35)
    p=[(math.cos(math.tau*j/n),math.sin(math.tau*j/n),z) for z in [0,1] for j in range(n)]
    r.shuffle(p)
    print(len(p), *(v for pt in p for v in pt))
ref = Path(os.environ.get("ORCA_REFERENCE", Path.home() / ".local/share/orcaslicer-rs/reference"))
for obj in sorted((ref / "tests/data").glob("*.obj")):
    verts = [line.split()[1:4] for line in obj.read_text().splitlines() if line.startswith("v ")]
    print(len(verts), *(v for pt in verts for v in pt))
