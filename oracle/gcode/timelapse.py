import os
import random
import sys

r = random.Random(int(os.environ.get("ORCA_SEED", 113)))
for i in range(int(sys.argv[1])):
    n = r.randrange(1, 14)
    print(*(r.randrange(-30000000, 280000000) for _ in range(4)), i % 4, n)
    for _ in range(n):
        print(*(r.randrange(240000000) for _ in range(2)), *(r.randrange(1000000, 99000000) for _ in range(2)))
