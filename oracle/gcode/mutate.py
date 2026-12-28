"""Mutate complete lines, keeping the file and its layer boundaries parseable."""
import os
import random
import sys

rng = random.Random(int(os.environ.get("ORCA_SEED", 255)))
for line in sys.stdin:
    if line.startswith(("G0 ", "G1 ", "G2 ", "G3 ")) and rng.randrange(8) == 0:
        fields = line.split()
        i = rng.randrange(1, len(fields))
        fields[i] = rng.choice("XYZEFIJPS") + str(rng.uniform(-10, 10))
        line = " ".join(fields) + "\n"
    sys.stdout.write(line)
