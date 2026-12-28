from pathlib import Path
import os
import sys
import random

root=Path(sys.argv[1])
Path("test.mtl").write_text("""newmtl blue
Ka 0.2 0.1 0.3
Kd 0.3 0.2 0.1
Ks 1 2 3
Ke 0.1 0.2 0.3
Tf 0.4 0.5 0.6
Tr 0.35
illum 2
Ns 12
Ni 1.5
d 0.3
map_Kd -s 1 2 3 -clamp on blue sky.png
newmtl green
Ka 0.6 0.3 0.1
Kd 0.9 1 0
""")
rng=random.Random(int(os.environ.get("ORCA_SEED", 255)))
for i in range(80):
    path=Path(f"model{i}.obj")
    with path.open("w") as f:
        print("mtllib test.mtl",file=f)
        for j in range(5):
            print("v",*(rng.uniform(-1,2) for _ in range(3+(i+j)%5)),file=f)
            print("vt",rng.random(),rng.random(),0,file=f)
        print("usemtl blue\nf -5/1 -4/2 -3/3 -2/4",file=f)
        if i%3: print("usemtl",("green" if i%2 else "missing"),file=f)
        print("f 3/4 2/6 5//1\nf 1 2 5",file=f)
    print(path)
for i,face in enumerate(["1 2","1 2 3 1 2","1 2 4",""]):
    path=Path(f"bad{i}.obj")
    path.write_text(f"v 0 0 0\nv 0 1 0\nv 0 0 1\nf {face}\n")
    print(path)
for path in sorted((root/"tests/data").glob("*.obj")):
    print(path)
