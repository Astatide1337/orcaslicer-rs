"""Mixed lazy and full flushes, with and without Klipper lookahead."""
import os
import random
import sys

rng = random.Random(int(os.environ.get("ORCA_SEED", 305)))
for i in range(int(sys.argv[1])):
    n = rng.randint(1, 35)
    print(i % 2, n, rng.randint(0, n))
    for j in range(n):
        d = rng.randint(1, 5000) / 100
        a = rng.randrange(200, 10000)
        v = rng.randrange(1, 500)
        limit = rng.uniform(0, v) if j else 0
        print(d, a, limit, v / 5, limit ** 2, d * a, limit / 2,
              v, int(v * v <= 2 * d * a))
