"""Emit reproducible grayscale and RGB adjustment requests."""
import random
import sys

rng = random.Random(int(sys.argv[1]))
for i in range(int(sys.argv[2])):
    cap = 10 if i < 12 else 80
    print(rng.randrange(1, cap), rng.randrange(1, cap), [1, 3][i % 2], rng.getrandbits(32),
          rng.uniform(-1.2, 1.2), rng.uniform(-1.2, 1.2),
          0 if i % 5 == 0 else rng.random(), 0 if i % 7 == 0 else rng.random(),
          0 if i % 3 == 0 else rng.uniform(-180, 180))
