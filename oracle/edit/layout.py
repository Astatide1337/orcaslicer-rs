import random
import sys

rng = random.Random(int(sys.argv[1]))
for i in range(int(sys.argv[2])):
    print(*(rng.uniform(3,50) for _ in range(3)), rng.choice([0,rng.uniform(-3,3)]),
          rng.uniform(0,2),rng.uniform(50,150),rng.randrange(6))
