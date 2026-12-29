import random
import sys
from pathlib import Path

rng = random.Random(int(sys.argv[1]))
for i in range(int(sys.argv[2])):
    n = rng.choice([0, 0, 6, 12, 20, 48])
    print(*(rng.uniform(0.2, 50) for _ in range(3)), n, rng.randrange(4*n if n else 13),
          rng.choice([1e8, 1e8, 1e8, 0.1, 1, 10, 100]), "-")
for path in sorted((Path.home()/".local/share/orcaslicer-rs/reference/tests/data").rglob("*.stl")):
    print(0,0,0,0,6,1e8,path)
