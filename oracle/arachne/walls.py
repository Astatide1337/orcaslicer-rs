"""Prefix the medial-axis rings with independently sampled wall parameters."""
import os
import random
import sys

rng = random.Random(int(os.environ.get("ORCA_SEED", 513)))
pick = rng.choice
for i, line in enumerate(sys.stdin):
    outer = pick([350000, 405000, 600000])
    inner = pick([375000, 450000, 510000])
    print(outer, inner, 0 if i % 97 == 0 else rng.randint(1, 6),
          pick([-25000, 0, 30000]), pick([0.12, 0.2, 0.28]),
          pick([0.18, 0.26, 0.315]), pick([0.045, 0.1, 0.16]), pick([0.5, 1.2]),
          pick([0.2, 0.4, 0.55]), pick([10, 20, 35, 55]), pick([0.025, 0.1, 0.18]),
          rng.randint(1, 5), i % 2, pick([12500, 250000, 500000]), pick([5000, 25000, 50000]),
          line.split(maxsplit=2)[2], end="")
