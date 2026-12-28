"""Mix writer calls across firmware flavors and state flags."""
import os
import random
import sys

rng = random.Random(int(os.environ.get("ORCA_SEED", 255)))
n = int(sys.argv[1])
for flavor in range(13):
    for flags in rng.sample(range(512), int(sys.argv[2])):
        print(flavor, flags, n)
        for _ in range(n):
            print(rng.choice("eeevatssfpruzhqmlLUXZVVVFABJKI"), rng.randrange(3), rng.randrange(2),
                  rng.uniform(-200, 200), rng.uniform(-200, 200),
                  rng.choice([0, 0.0000005, rng.uniform(-1, 1)]))
