"""Seeded display parameters, overlapping contours, holes and clipped edges."""
import random
import sys

rng = random.Random(int(sys.argv[1]))
for i in range(int(sys.argv[2])):
    w, h = rng.randint(2, 72), rng.randint(2, 64)
    if i % 10 == 9:
        w, h = 2 + (i // 10) % 5, 2 + i % 4
    x, y = rng.uniform(1, 10), rng.uniform(1, 10)
    count = rng.randint(1, 4)
    print(w, h, x, y, rng.choice([0, 1, 2.2, rng.uniform(0.01, 4)]),
          i % 2, i // 2 % 2, i // 4 % 2, count, end=" ")
    for j in range(count):
        holes = rng.randrange(3)
        print(holes, end=" ")
        for k in range(holes + 1):
            n = rng.randint(3, 12)
            print(n, end=" ")
            for _ in range(n):
                print(*(round(rng.uniform(-0.3, 1.3) * d * 1e6) for d in (x, y)), end=" ")
    print()
