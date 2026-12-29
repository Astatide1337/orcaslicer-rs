import random, sys
from pathlib import Path
rng = random.Random(int(sys.argv[1]))
for i in range(int(sys.argv[2])):
    print(*(rng.uniform(0.2, 50) for _ in range(3)), "-")
for path in sorted((Path.home()/".local/share/orcaslicer-rs/reference/tests/data").rglob("*.stl")):
    print(0,0,0,path)
