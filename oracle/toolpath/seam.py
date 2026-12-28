import random
import sys

rng = random.Random(int(sys.argv[1]))
for _ in range(int(sys.argv[2])):
    w, h = (rng.randrange(1000000, 30000000) for _ in range(2))
    print(w, h, rng.randrange(-w, 2*w), rng.randrange(-h, 2*h), rng.randrange(3),
          rng.randrange(2), rng.randrange(200000), rng.uniform(.1, 30),
          rng.randrange(200000, 1500000), rng.random(), rng.randrange(100000))
