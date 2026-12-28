import os
import random
import sys

rng = random.Random(int(os.environ.get("ORCA_SEED", 785)))
rand = rng.randint
for i in range(int(sys.argv[1])):
    n = rand(2, 22)
    row = [rand(200000, 650000), n]
    step = rand(100000, 3000000)
    for k in range(n):
        x, y = rand(-2, 2)*step, rand(-2, 2)*step
        points = [(x, y)]
        for _ in range(rand(0, 5)):
            points.append((x+rand(-30000, 30000), y+rand(-30000, 30000)))
        points.append((x+rand(-1, 1)*step, y+rand(-1, 1)*step))
        row.extend([rand(0, 1), len(points)])
        for x, y in points:
            row.extend([x, y, rand(200000, 600000)])
    print(*row)
