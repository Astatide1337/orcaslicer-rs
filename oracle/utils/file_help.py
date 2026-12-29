"""Test sparse bed assets and portable display paths against the pinned utility."""
import argparse
import json
from pathlib import Path
import random
import subprocess
import tempfile

parser = argparse.ArgumentParser()
parser.add_argument("--reference")
parser.add_argument("--record", type=Path)
parser.add_argument("--fixtures", type=Path)
parser.add_argument("--rust", required=True)
parser.add_argument("--seed", type=int, default=60871)
args = parser.parse_args()
rng = random.Random(args.seed)
with tempfile.TemporaryDirectory() as temp:
    cases = []
    paths = []
    for i in range(64):
        name = str(i) + "".join(rng.choices('\\é字 _"', k=12)) + ".svg"
        path = Path(temp) / name
        paths.append(str(path))
        size = None if i % 8 == 0 else -1 if i % 8 == 1 else 3 * 1024 * 1024 + rng.choice((-1, 0, 1, -1024, 1024))
        cases.append([name, size])
    stored = json.loads(args.fixtures.read_text()) if args.fixtures else None
    if stored is not None:
        cases = [case for case, _ in stored]
        paths = [str(Path(temp) / name) for name, _ in cases]
    for path, (_, size) in zip(paths, cases, strict=True):
        if size is None:
            continue
        if size == -1:
            Path(path).mkdir()
        else:
            with open(path, "wb") as f:
                f.truncate(size)
    data = "\n".join(paths) + "\n"

    def replay(program):
        output = subprocess.check_output([program], input=data, text=True).splitlines()
        return [line.replace(temp + "/", "", 1) for line in output]

    expected = replay(args.reference) if args.reference else [result for _, result in stored]
    assert replay(args.rust) == expected
    if args.record:
        indices = [0, 1, 2, 3, 4, 7, 12, 19]
        args.record.write_text(json.dumps([[cases[i], expected[i]] for i in indices], ensure_ascii=False, indent=2) + "\n")
print(f"{len(cases)}/{len(cases)} custom-bed asset cases matched (seed {args.seed})")
