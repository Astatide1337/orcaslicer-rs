"""Deterministic sequences for Extruder and GCodeFormatter."""
import os
import random
import sys

rng = random.Random(int(os.environ.get("ORCA_SEED", 255)))
count = int(sys.argv[1])
print(count)
for _ in range(count):
    def angle():
        return rng.choice([0, 90, 45, -45, 180, 0.0001, rng.uniform(-180, 180)])
    remap = rng.choice([[0, 1, 2], rng.sample(range(9), 3)])
    print(rng.randrange(4), rng.randrange(2), rng.randrange(2), angle(), angle(),
          *remap, *(rng.uniform(-200, 200) for _ in range(3)))
for shared in range(2):
    for relative in range(2):
        print(shared, relative, count)
        for step in range(count):
            op = rng.choice("eeeeeeeeerrrruuzspca")
            x = rng.choice([0, 0.0001, 0.0000005, 0.5, rng.uniform(0, 10)])
            if op == "c":
                x = rng.randrange(-1, 4)
            if op in "ep" and rng.randrange(2):
                x = -x
            print(rng.randrange(3), op, x, rng.choice([0, 0.0001, rng.random()]), rng.randrange(2))
