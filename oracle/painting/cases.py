import random
import sys

rng = random.Random(int(sys.argv[1]))
for mask in (0, 3, 6, 21, 255, 768, 4095):
    for fuzzy in (0, 1):
        print(fuzzy, 4, 3, 2, 0, 0, -5000000, -4000000, 5000000, -4000000,
              5000000, 4000000, -5000000, 4000000, *[(mask >> j) & 1 for j in range(12)])

for i in range(int(sys.argv[2])):
    fuzzy = rng.randrange(2)
    x, y = rng.randint(3, 14)*1000000, rng.randint(3, 14)*1000000
    if i % 4 == 0:
        x, y = rng.randint(3000, 14000)*1000, rng.randint(3000, 14000)*1000
    ring = [(-x, -y), (x, -y), (x, y), (-x, y)]
    if i % 3 == 1:
        ring = [(-x, -y), (x, -y), (x, 0), (0, y), (-x, y)]
    if i % 7 == 0:
        ring = [(-x, -y), (x, -y), (x, 0), (0, 0), (0, y), (-x, y)]
    n = len(ring)
    print(fuzzy, n, rng.randint(1, 6), rng.randint(0, 3), rng.choice([0, .6, 1.5]),
          rng.choice([0, .3]), *(c for p in ring for c in p),
          *[rng.randrange(3-fuzzy) for _ in range(4*n-4)])
