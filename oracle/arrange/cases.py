"""Generate scaled plate coordinates and indexed tetrahedra."""
import random
import sys

for seed in map(int, sys.argv[1:]):
    rng = random.Random(seed)
    for i in range(1000):
        n = 1 if i % 3 == 0 else rng.randint(2, 10)
        k = int(i % 5 == 0)
        data = [rng.choice("BCIP"), rng.randrange(2), rng.randrange(2),
                200000000, 200000000, n, -k if i % 10 == 0 else k]
        for j in range(n+k):
            w, h = (rng.randint(5, 80)*1000000 for _ in range(2))
            data.extend([rng.randrange(3), rng.choice([0, 1000000]), 0, 0, 4,
                         0, 0, w, 0, w, h, 0, h])
        print(*data)
    for i in range(1000):
        x, y, z = [rng.randint(1, 100) for _ in range(3)]
        print("O", i % 2, 4, 4, 0, 0, 0, x, 0, 0, 0, y, 0,
              rng.randrange(x), rng.randrange(y), z,
              0, 2, 1, 0, 1, 3, 0, 3, 2, 1, 2, 3)
