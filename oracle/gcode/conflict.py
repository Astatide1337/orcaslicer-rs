"""Exercise raster order, coincident endpoints and the two support thresholds."""
import os
import random
import sys

r = random.Random(int(os.environ.get("ORCA_SEED", 472)))
for i in range(int(sys.argv[1])):
    n = r.randrange(2, 16)
    print(n)
    for j in range(n):
        x, y, u, v = [r.randrange(-6000000, 6000000) for _ in range(4)]
        if i % 5 == 0:
            y = v = 0
        if i % 5 == 1:
            u = 0
            v = 0
        print(x, y, u, v, r.randrange(6), r.choice([1, 2, 14, 15, 16]), end=" ")
    words = [";TYPE:Skirt", " ; FEATURE: Inner wall", ";HEIGHT:0.2", "; CHANGE_LAYER",
             "; WIPE_START", ";WIPE_END", "T1", " T23 ", "T999", "T0 ; tool", "G1 X2",
             "G0 Y-0.12345 Z0.2", "G2 X-1.23456789 Y0.482 I2 J1", "G1 Z-.1234; test"]
    print("|".join(r.choices(words, k=r.randrange(1, 12))))
