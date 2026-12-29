import random
import sys

rng = random.Random(int(sys.argv[1]))
for i in range(int(sys.argv[2])):
    n = rng.randint(2, 16)
    print(n, *[v for j in range(n) for v in (rng.randrange(256), rng.randrange(256), rng.randrange(256), int(i % 2 and j >= n // 2))])
