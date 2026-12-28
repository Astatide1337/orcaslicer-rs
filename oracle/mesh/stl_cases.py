from pathlib import Path
import os
import random
import struct
import sys

root=Path(sys.argv[1])
for folder in ["tests/data/test_stl","resources/calib"]:
    for path in sorted((root/folder).rglob("*.[sS][tT][lL]")):
        print(path)

rng=random.Random(int(os.environ.get("ORCA_SEED", 255)))
for i in range(100):
    path=Path(f"generated-{i}.stl")
    vertices=[tuple(rng.uniform(-25,25) for _ in range(3)) for _ in range(4)]
    faces=[(0,2,1),(0,1,3),(0,3,2),(3,1,2)]
    if i%3==0:
        faces[1]=(1,0,3)
    if i%5==0:
        faces.append((2,2,1))
    if i%7==0:
        faces.pop()
    if i%11==0:
        vertices.append(tuple(v+0.001 for v in vertices[0]))
        faces[1]=(4,1,3)
    with path.open("wb") as f:
        f.write(bytes(80)+struct.pack("<I",len(faces)))
        for face in faces:
            f.write(struct.pack("<12fH",0,0,0,*(v for j in face for v in vertices[j]),0))
    print(path)
