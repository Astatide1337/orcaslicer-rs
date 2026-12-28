import os
import random
import sys

rng = random.Random(int(os.environ.get("ORCA_SEED", 255)))
for _ in range(int(sys.argv[1])):
    rows = []
    for acc in range(rng.randrange(1, 5)):
        for flow in range(rng.randrange(1, 8)):
            rows.append((rng.random(), flow, acc * 1000))
    rng.shuffle(rows)
    print(len(rows))
    for row in rows:
        print(*row, sep=",")
    print(rng.uniform(-0.1, 4), rng.uniform(-10, 4800))
