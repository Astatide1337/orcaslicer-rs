import random, sys
from pathlib import Path
rng = random.Random(int(sys.argv[1]))
for i in range(int(sys.argv[2])):
    print(*(rng.uniform(0.2, 50) for _ in range(3)), "-")
for path in sorted((Path.home()/".local/share/orcaslicer-rs/reference/tests/data").rglob("*.stl")):
    print(0,0,0,path)
for i in range(int(sys.argv[2])):
    x,y,z = (rng.randrange(1,500)/8 for _ in range(3))
    p = rng.choice([[0,0,0],[0,y/2,0],[x/2,y/2,0],[rng.random(),rng.random(),0]])
    world = [rng.uniform(-3,3) for _ in range(12)]
    print(x,y,z,"+",rng.randrange(2),int(i%7==0),*p,*world)
for i in range(int(sys.argv[2])):
    print(rng.uniform(0.5,40),rng.uniform(1,50),rng.choice([5,6,8,12,16,32,64]),"c")
for i in range(int(sys.argv[2])):
    r = rng.uniform(0.5,40)
    print(r, rng.uniform(1,50), rng.choice([12,16,32,64]), "r", 0, 0, 0,r,0,
          *(rng.uniform(-3,3) for _ in range(12)))
