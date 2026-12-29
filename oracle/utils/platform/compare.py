"""Compare the pinned Linux platform probe with the Rust implementation."""
import argparse
import json
import os
from pathlib import Path
import random
import subprocess
import tempfile

parser = argparse.ArgumentParser()
parser.add_argument("--reference", type=Path)
parser.add_argument("--rust", type=Path, required=True)
parser.add_argument("--seed", type=int, default=72131)
parser.add_argument("--record", type=Path)
args = parser.parse_args()
fixtures = Path(__file__).with_name("fixtures.json")
if args.reference:
    rng = random.Random(args.seed)
    cases = []
    kernels = ["", "Linux Chromium OS", "Linux Microsoft", "Chromium OS microsoft",
               "LiNUX microsoft", "linux MICROSOFT", "linux\nChromium OS", "linux\0Microsoft"]
    for index in range(128):
        phrase = rng.choice(kernels)
        if index < 8:
            phrase = kernels[index]
        elif index > 100:
            phrase = "x" * rng.randrange(4078, 4102) + phrase
        cases.append({"version": phrase, "flags": rng.choice(["", "d", "i", "di"])})
else:
    cases = json.loads(fixtures.read_text())

with tempfile.TemporaryDirectory() as tmp:
    work = Path(tmp)
    stored = []
    for case in cases:
        version = case["version"].encode()
        flags = case["flags"]
        if args.reference:
            (work / "proc-version").write_bytes(version)
            (work / "run-wsl").unlink(missing_ok=True)
            if "d" in flags:
                (work / "run-wsl").touch()
            env = os.environ.copy()
            env.pop("WSL_INTEROP", None)
            if "i" in flags:
                env["WSL_INTEROP"] = ""
            case["expected"] = subprocess.check_output([args.reference.resolve()], cwd=work, env=env).decode().strip()
        actual = subprocess.check_output([args.rust.resolve(), flags], input=version).decode().strip()
        assert actual == case["expected"], (case, actual)
        if len(stored) < 16 and len(version) < 300:
            stored.append(case)
    if args.record:
        args.record.write_text(json.dumps(stored, ensure_ascii=False, indent=2) + "\n")

print(f"{len(cases)}/{len(cases)} platform probes matched")
