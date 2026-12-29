"""Two overlapping masks, random grayscale and colour PNGs, blend modes and smoothing."""
import random, struct, sys, zlib
from pathlib import Path

rng = random.Random(int(sys.argv[1]))
def chunk(name, data):
    return struct.pack(">I", len(data)) + name + data + struct.pack(">I", zlib.crc32(name+data))
def case(path):
    width, height = rng.randrange(2,7), rng.randrange(2,7)
    channels, color = rng.choice([(1,0),(3,2),(4,6)])
    hdr = struct.pack(">IIBBBBB", width,height,8,color,0,0,0)
    rows = b''.join(b'\0'+rng.randbytes(width*channels) for _ in range(height))
    png = b'\x89PNG\r\n\x1a\n'+chunk(b'IHDR',hdr)+chunk(b'IDAT',zlib.compress(rows))+chunk(b'IEND',b'')
    args = [*(rng.uniform(1,30) for _ in range(3)), rng.uniform(5,50) if path=="-" else 10000,
          rng.uniform(.02,2),rng.uniform(1,30),rng.uniform(-180,180),rng.random(),
          rng.choice([4095,rng.randrange(1,4096)]),rng.randrange(3),rng.randrange(5),
          rng.random(),rng.randrange(3)]
    print(*args,0,0,png.hex(),path)
    print(*args,5,0,png.hex(),path)
    print(*args,[10,11,12,14,15][args[10]],0,png.hex(),path)
    print(*args,[1,2,4][args[9]],args[11],png.hex(),path)
for i in range(int(sys.argv[2])):
    case("-")
for path in sorted((Path.home()/".local/share/orcaslicer-rs/reference/tests/data").rglob("*.stl")):
    case(path)
