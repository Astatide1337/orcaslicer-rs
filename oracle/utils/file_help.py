"""Test sparse bed assets and portable display paths against the pinned utility."""
import argparse
from pathlib import Path
import random
import subprocess
import tempfile

parser = argparse.ArgumentParser()
parser.add_argument("--reference", required=True)
parser.add_argument("--rust", required=True)
parser.add_argument("--seed", type=int, required=True)
args = parser.parse_args()
rng = random.Random(args.seed)
with tempfile.TemporaryDirectory(dir="/work") as temp:
    paths = []
    for i in range(64):
        path = Path(temp) / (str(i) + "".join(rng.choices('\\é字 _"', k=12)) + ".svg")
        paths.append(str(path))
        if i % 8 == 0:
            continue
        if i % 8 == 1:
            path.mkdir()
            continue
        with path.open("wb") as f:
            f.truncate(3 * 1024 * 1024 + rng.choice((-1, 0, 1, -1024, 1024)))
    data = "\n".join(paths) + "\n"
    cpp = subprocess.check_output([args.reference], input=data, text=True).splitlines()
    rust = subprocess.check_output([args.rust], input=data, text=True).splitlines()
    assert len(cpp) == len(rust) == len(paths)
    for i, (a, b) in enumerate(zip(cpp, rust, strict=True)):
        assert a == b, (i, a, b)
print(f"64/64 custom-bed asset cases matched (seed {args.seed})")
