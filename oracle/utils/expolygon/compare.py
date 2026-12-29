"""Compare all contour and hole vertex offsets in seeded polygon sets."""
import argparse
import json
from pathlib import Path
import random
import subprocess

parser = argparse.ArgumentParser()
parser.add_argument("--reference", type=Path)
parser.add_argument("--rust", type=Path, required=True)
parser.add_argument("--seed", type=int, default=72329)
parser.add_argument("--record", type=Path)
args = parser.parse_args()


def run(executable, inputs):
    result = subprocess.run([executable], input="\n".join(inputs) + "\n", capture_output=True, check=True, text=True)
    return result.stdout.splitlines()


if args.reference:
    rng = random.Random(args.seed)
    inputs = ["", "4 7 0 5 0 2 3 1"]
    for _ in range(256):
        shapes = []
        for _ in range(1 + rng.randrange(10)):
            rings = 1 + rng.randrange(5)
            shapes.extend([rings, 1 + rng.randrange(12), *(rng.randrange(12) for _ in range(rings - 1))])
        inputs.append(" ".join(map(str, shapes)))
    expected = run(args.reference, inputs)
else:
    inputs, expected = zip(*json.loads(Path(__file__).with_name("fixtures.json").read_text()), strict=True)
actual = run(args.rust, inputs)
assert len(actual) == len(expected)
for index, (rust, original) in enumerate(zip(actual, expected, strict=True)):
    assert rust == original, (index, inputs[index], rust, original)
if args.record:
    args.record.write_text(json.dumps(list(zip(inputs, expected, strict=True))[:10], indent=2) + "\n")
print(f"{len(inputs)}/{len(inputs)} expolygon indices matched")
