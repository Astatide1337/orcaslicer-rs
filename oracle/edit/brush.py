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
for i in range(int(sys.argv[2])):
    print(*(rng.uniform(0.3, 3) for _ in range(3)), rng.uniform(0.1, 2), 0, 7+i%2,
          rng.randrange(12), rng.randint(1,32), rng.randrange(2), rng.randrange(2), "-")
for path in sorted((Path.home()/".local/share/orcaslicer-rs/reference/tests/data").rglob("*.stl")):
    for tool in (7,8):
        print(0,0,0,1,0,tool,rng.randrange(12),2,0,0,path)
for i in range(int(sys.argv[2])):
    print(*(rng.uniform(0.3, 2) for _ in range(3)), rng.uniform(0.1, 2), 0,
          rng.choice([0,1,2,7,8]),rng.randrange(12),rng.choice([1,2]),rng.randrange(2),rng.randrange(2),
          "@",i%4,*(rng.uniform(.5,2) for _ in range(3)),rng.uniform(0,3),rng.choice([0,0,0,45,80]))
