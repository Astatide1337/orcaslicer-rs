"""Sample scaled vertices without depending on the Rust mesh importer."""
from pathlib import Path
import os
import itertools
import random
import struct
import sys

rng = random.Random(int(os.environ.get("ORCA_SEED", 255)))
for i, case in enumerate([
    [0]*12, [1,2,3]*4, [1,0,0,-1,0,0,0,0,0,1,0,0],
    [0,0,0,0,12,0,0,6,5,0,7,9], [0,0,0,9,9,8,0,9,0,9,0,0],
    [0,0,0,1,1,1,2,2,2,3,3,3], [0,0,0,1,0,0,0,1,0,0,0,0],
]):
    print(i%2, [0,0.5,-0.5,0.49999999999999994,1.5,-1.5,3][i], *case)
for i in range(10000):
    n = [3,10**8,10**10][i%3]
    print(i%2, rng.uniform(-10,10), *(rng.randint(-n,n) for _ in range(12)))

def vertices(path):
    with path.open("rb") as f:
        header = f.read(84)
        if len(header)==84 and path.stat().st_size == 84+50*int.from_bytes(header[80:],"little"):
            while facet := f.read(50):
                yield from struct.iter_unpack("<fff",facet[12:48])
        else:
            f.seek(0)
            for line in f:
                fields = line.split()
                if fields and fields[0] in (b"v",b"vertex"):
                    yield tuple(map(float,fields[1:4]))

root = Path(sys.argv[1])
models = sorted((root/"tests/data").glob("*.obj"))
for directory in ["tests/data/test_stl","resources/handy_models","resources/calib"]:
    models.extend(sorted((root/directory).rglob("*.[sS][tT][lL]")))
count = 0
for path in models:
    pts = list(itertools.islice(vertices(path),256))
    if len(pts)<4:
        continue
    count += 1
    for _ in range(16):
        print(0, rng.uniform(-3,3), *(int(v/1e-6) for p in rng.sample(pts,4) for v in p))
print(f"sampled {count} models",file=sys.stderr)

# handy_models ships 3MF and Draco files, not loose STL files.
import zipfile
import xml.etree.ElementTree as ET
for path in sorted((root/"resources/handy_models").glob("*.3mf")):
    with zipfile.ZipFile(path) as archive:
        for name in sorted(archive.namelist()):
            if not name.endswith(".model"):
                continue
            with archive.open(name) as stream:
                points = (tuple(float(el.attrib[k]) for k in "xyz")
                          for _,el in ET.iterparse(stream) if el.tag.endswith("}vertex"))
                pts = list(itertools.islice(points,256))
            if len(pts)>=4:
                print(f"sampled {path.name}/{name}", file=sys.stderr)
                for _ in range(16):
                    print(0,rng.uniform(-3,3),*(int(v/1e-6) for p in rng.sample(pts,4) for v in p))
