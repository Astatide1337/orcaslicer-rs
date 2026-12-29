import random
import sys

rng = random.Random(int(sys.argv[1]))
for i in range(int(sys.argv[2])):
    x, y, z = [rng.uniform(5, 60) for _ in range(3)]
    h = rng.uniform(-1, z+1)
    angle = 0 if i % 3 == 0 else rng.uniform(-1.5, 1.5)
    flags = rng.choice([1, 2, 3, 7]) | rng.randrange(16) << 3
    if i % 7 == 0:
        flags |= 512
    print(x, y, z, h, angle, flags, 0, 0, 0, 0, 0, -1, "-")
    if i % 20 == 0:
        print(x, y, z, z / 2, angle, 2051, 0, 0, 0, 0, 0, -1, "-")
    if i % 10 == 0:
        print(60, y, 30, 15, rng.uniform(-0.1, 0.1), rng.choice([3,7,99]), rng.randint(1,3),
              rng.uniform(2,5), rng.uniform(5,9), rng.uniform(0.95,1.35), rng.uniform(0,0.1), -1, "-")
    if i % 5 == 0:
        print(x, y, z, h, 0, 131, 0, 0, 0, 0, 0, rng.randrange(3), "-")

from pathlib import Path
data = Path.home() / ".local/share/orcaslicer-rs/reference/tests/data"
for path in sorted(data.rglob("*.stl")):
    print(0, 0, 0, rng.uniform(1,10), rng.uniform(-0.3,0.3), 99, 0, 0, 0, 0, 0, -1, path)
