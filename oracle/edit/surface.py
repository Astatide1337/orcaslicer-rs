"""Compare both stages independently. Run with the C++ driver and Rust replay paths."""
from pathlib import Path
import random
import subprocess
import sys

sys.path.insert(0, "oracle")
import limit

reference, replay, seed, count = sys.argv[1:]
rng = random.Random(int(seed))
cases = Path("oracle/edit/surface.txt").read_text().splitlines()[:4]
for i in range(int(count)):
    x, y = rng.randrange(-15000, 5000), rng.randrange(-15000, 5000)
    a, b = x + rng.randrange(200, 9500), y + rng.randrange(200, 9500)
    depth = rng.randrange(1, 200) / 100
    cases.append(f"{i % 2} {i % 14} {depth} 4 {x} {y} {a} {y} {a} {b} {x} {b}")


def run(program, lines):
    data = "\n".join(lines) + "\n"
    result = subprocess.check_output([program], input=data, text=True).splitlines()
    if len(result) != len(cases):
        sys.exit(f"{program} returned {len(result)} of {len(cases)} results")
    return result


expected = run(reference, cases)
if expected != run(reference, cases):
    sys.exit("C++ surface runs differ")
patches, models = zip(*(line.split(" m ") for line in expected))
if tuple(run(replay, [f"{c} | {p}" for c, p in zip(cases, patches)])) != models:
    sys.exit("cut2model differs for the C++ patch")
print(f"cut2model matched {len(models)} C++ patches")
actual = run(replay, cases)
different = [i for i, pair in enumerate(zip(actual, models)) if pair[0] != pair[1]]
if different:
    counts = sum(a.split()[0] != b.split()[0] for a, b in zip(actual, models))
    sys.exit(f"{len(different)}/{len(models)} projected meshes differ, {counts} vertex counts differ. First case {cases[different[0]]}")
