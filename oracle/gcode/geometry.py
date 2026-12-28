import os
import random
import sys

rng = random.Random(int(os.environ.get("ORCA_SEED", 255)))
for _ in range(int(sys.argv[1])):
    print(*(rng.randint(-1000000, 11000000) for _ in range(4)),
          rng.uniform(.1, .7), rng.uniform(0, 1200), rng.uniform(150, 300),
          "M6211", *(a + str(rng.uniform(0, top)) for a, top in
                     zip("KMNPRS", [400, 700, 700, 25000, 400, 400]) if rng.randrange(2)))
