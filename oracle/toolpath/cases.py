import random
import sys

rng = random.Random(int(sys.argv[1]))
for i in range(int(sys.argv[2])):
    n = rng.randrange(1, 18)
    points = []
    for _ in range(n):
        points.extend(rng.randrange(1, 10 if i % 3 else 500) * 100000 for _ in range(4))
        points.append(rng.randrange(3))
    print(rng.randrange(8), i % 4, rng.uniform(.3, .9), rng.uniform(.05, .25),
          rng.choice([0, rng.uniform(90, 160)]), rng.uniform(.25, 2), n, *points)
