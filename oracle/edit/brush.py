import random
import sys
from pathlib import Path

rng = random.Random(int(sys.argv[1]))
for i in range(int(sys.argv[2])):
    print(*(rng.uniform(0.3, 3) for _ in range(3)), rng.uniform(0.1, 2), rng.choice([-1,0,30,60,89,90]),
          i % 7, rng.randrange(12), rng.randint(1,32), rng.randrange(2), rng.randrange(2), "-")
for path in sorted((Path.home()/".local/share/orcaslicer-rs/reference/tests/data").rglob("*.stl")):
    for tool in range(5):
        print(0,0,0,1,45,tool,rng.randrange(12),2,int(tool>=3),0,path)
