"""Compare all Unicode scalars and randomized paths with the pinned wrapper."""
import argparse
import json
from pathlib import Path
import random
import subprocess

parser = argparse.ArgumentParser()
parser.add_argument("--reference")
parser.add_argument("--rust", required=True)
parser.add_argument("--seed", type=int, default=74119)
parser.add_argument("--record", type=Path)
args = parser.parse_args()


def replay(program, inputs):
    stdin = "".join(flag + text + "\n" for flag, text in inputs).encode()
    stdout = subprocess.check_output([program], input=stdin, timeout=25)
    return stdout.decode().split("\n")[:-1]


if args.reference:
    rng = random.Random(args.seed)
    alphabet = "éæǽ€œ𝄞æß가<>:?*ﬄ/\\|Ｖ\0⁴"
    paths = [(str(i % 2), "".join(rng.choices(alphabet, k=rng.randrange(1, 48)))) for i in range(192)]
    unicode = "".join(chr(cp) for cp in range(0x110000) if not 0xD800 <= cp <= 0xDFFF and cp not in (10, 13))
    blocks = [("0", unicode[i:i + 4096]) for i in range(0, len(unicode), 4096)]
    inputs = paths + blocks
    reference = replay(args.reference, inputs)
    if args.record:
        args.record.write_text(json.dumps(list(zip(paths[:24], reference[:24], strict=True)), ensure_ascii=False) + "\n")
else:
    inputs, reference = zip(*json.loads(Path(__file__).with_name("ascii_fixtures.json").read_text()), strict=True)

actual = replay(args.rust, inputs)
assert len(reference) == len(actual) == len(inputs)
for index, (a, b) in enumerate(zip(reference, actual, strict=True)):
    assert a == b, (index, repr(a[:180]), repr(b[:180]))
print(f"{len(inputs)}/{len(inputs)} ASCII folding cases matched (seed {args.seed})")
