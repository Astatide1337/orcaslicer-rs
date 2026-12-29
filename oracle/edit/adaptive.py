import random
import sys

rng = random.Random(int(sys.argv[1]))
for i in range(int(sys.argv[2])):
    print(*(rng.uniform(1, 20) for _ in range(3)),
          rng.choice([0, rng.uniform(.5, 10)]), rng.choice([0, rng.uniform(.1, 10)]),
          rng.uniform(.1, 4), rng.choice([0, rng.uniform(.01, .2)]),
          rng.choice([0, rng.uniform(.25, 5)]), rng.randint(12, 100 if i < 8 else 500),
          rng.getrandbits(26), rng.randrange(16))
