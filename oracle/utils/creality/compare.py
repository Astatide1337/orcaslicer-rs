"""Compare the pinned CFS response parser against Rust with synthetic status."""
import argparse
import json
from pathlib import Path
import random
import subprocess

parser = argparse.ArgumentParser()
parser.add_argument("--reference")
parser.add_argument("--rust", required=True)
parser.add_argument("--seed", type=int, default=63121)
parser.add_argument("--record", type=Path)
args = parser.parse_args()

def run(bin_path, inputs):
    stdin = "".join(json.dumps(item) + "\n" for item in inputs).encode()
    return [json.loads(line) for line in subprocess.check_output([bin_path], input=stdin, timeout=15).splitlines()]

if args.reference:
    rng = random.Random(args.seed)
    mocks = ["not json", "{}", '{"result":{"status":{"box":{/*']
    for i in range(200):
        ids = [f"{j:06}" for j in range(1, 11)] + ["005001", "unknown", 22, None]
        box = {"same_material":[["005001","F054C4",[0, 1],"CR-Silk PLA"],["005001","1",[2],"dup"],[3],None]}
        for number in range(1,5):
            if rng.randrange(5):
                box[f"T{number}"] = {"state":rng.choice(["connect","disconnect","Connect"]),
                                     "material_type":rng.choices(ids, k=rng.randrange(7)),
                                     "color_value":rng.choices(["0FFA035","00AA00","x//comment",44], k=rng.randrange(7))}
        data = json.dumps({"result":{"status":{"box":box}}}, separators=(",",":"))
        if i % 2:
            data = "/* header */\n" + data + " // trailer\n"
        mocks.append(data)
    expected = run(args.reference, mocks)
else:
    mocks, expected = zip(*json.loads(Path(__file__).with_name("fixtures.json").read_text()), strict=True)

actual = run(args.rust, mocks)
assert actual == list(expected)
if args.record:
    args.record.write_text(json.dumps(list(zip(mocks[:12],expected[:12],strict=True))) + "\n")
print(f"{len(mocks)}/{len(mocks)} Creality CFS replies matched (seed {args.seed})")
