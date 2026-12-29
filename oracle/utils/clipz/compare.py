"""Compare order, coordinates, source labels and area bits of clipped Z paths."""
import argparse
import json
from pathlib import Path
import random
import subprocess

parser = argparse.ArgumentParser()
parser.add_argument("--reference")
parser.add_argument("--rust", required=True)
parser.add_argument("--seed", type=int, default=73841)
parser.add_argument("--record", type=Path)
args = parser.parse_args()


def run(program, cases):
    result = subprocess.run([program], input="\n".join(cases) + "\n", capture_output=True, check=True, text=True)
    return result.stdout.splitlines()


def rectangle(x, y, w, h, label):
    return [(x,y,label),(x+w,y,label),(x+w,y+h,label),(x,y+h,label)]


def flatten(paths):
    return [len(paths), *(n for path in paths for n in [len(path), *(v for vertex in path for v in vertex)])]


if args.reference:
    rng = random.Random(args.seed)
    cases = []
    for i in range(228):
        open_subject = bool(i % 3)
        x, y = rng.randrange(-40, 41), rng.randrange(-40, 41)
        clip = rectangle(x,y,rng.randrange(2,20),rng.randrange(2,20),7)
        if open_subject:
            subject = [[(x-10,y+i%20,1),(x+4,y+i%13,1),(x+30,y+i%25,1)]]
        else:
            subject = [rectangle(x-7,y+i%20,13,14,1)]
        if i >= 192 and i%3 == 2:
            subject = [[(x+1,y,7),(x,y,9),(x,y+1,3),(x,y,-4)]]
        values = [i%4 if i<192 else 4+i%3, int(open_subject), (i//2)%2, int(i%5!=0), *flatten(subject), *flatten([clip])]
        cases.append(" ".join(map(str,values)))
    expected = run(args.reference, cases)
else:
    cases, expected = zip(*json.loads(Path(__file__).with_name("fixtures.json").read_text()), strict=True)

actual = run(args.rust, cases)
assert len(expected) == len(actual)
for sample, original, rust in zip(cases, expected, actual, strict=True):
    assert original == rust, (sample, original, rust)
if args.record:
    pairs = list(zip(cases,expected,strict=True))
    args.record.write_text(json.dumps(pairs[:12] + pairs[-4:],indent=2) + "\n")
print(f"{len(cases)}/{len(cases)} labelled clip cases matched")
