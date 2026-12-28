"""Restore cooling and extrusion role markers on runs of original moves."""
import random
import sys

rng = random.Random(255)
remaining = 0
for line in sys.stdin:
    if line.startswith("G1 ") and " E" in line and (" X" in line or " Y" in line):
        if not remaining:
            role = rng.choice([1, 2, 3, 4, 5, 8, 9, 14])
            print(f";_EXTRUSION_ROLE:{role}")
            print(f"G1 F{rng.randrange(300, 10000)};_EXTRUDE_SET_SPEED" +
                  (";_EXTERNAL_PERIMETER" if role == 2 else ""))
            remaining = rng.randrange(2, 20)
        remaining -= 1
        sys.stdout.write(line)
        if not remaining:
            print(";_EXTRUDE_END")
    else:
        if remaining:
            print(";_EXTRUDE_END")
            remaining = 0
        sys.stdout.write(line)
if remaining:
    print(";_EXTRUDE_END")
