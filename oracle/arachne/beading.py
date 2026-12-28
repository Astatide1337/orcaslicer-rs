import os
import random
import sys

rng = random.Random(int(os.environ.get("ORCA_SEED", 8821)))
pick = rng.choice
for i in range(int(sys.argv[1])):
    outer = pick([350001, 400000, 650000])
    inner = pick([345600, 450000, 600001])
    limit = 2 * rng.randint(1, 8)
    t = pick([0, 90000, outer, outer*2, rng.randint(1, 10000000), outer*2+inner*(limit-1)-10000])
    print(outer, inner, pick([300000, 500001]), pick([0.4, 0.85]), i%2,
          pick([200000, 325000]), pick([60000, 110000]), pick([0.45, 0.5, 0.67]),
          pick([0.38, 0.5]), limit, pick([-50000, 0, 0, 75000]), rng.randint(1, 5),
          pick([0.3, 0.6]), t, rng.randint(0,limit), pick([-1, -1, rng.randint(0, limit+1)]))
