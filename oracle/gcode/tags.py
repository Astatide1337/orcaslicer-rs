"""Reinsert intermediate PA markers and fan changes into exported moves."""
import random
import sys

rng = random.Random(255)
for line in sys.stdin:
    if line.startswith("G1 ") and rng.randrange(10) == 0:
        print(f"; PA_CHANGE:T{rng.randrange(3)} MM3MM:{rng.random():.6f} "
              f"ACCEL:{rng.randrange(500,4000)} BR:{rng.randrange(2)} "
              f"RC:{rng.randrange(2)} OV:{rng.randrange(2)}")
        if rng.randrange(2):
            print("G1 F" + str(rng.randrange(600, 6000)))
        print("M106 S" + str(rng.randrange(256)))
    sys.stdout.write(line)
