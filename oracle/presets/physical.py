"""physical.py SCRATCH CPP SEED COUNT. Replay local printer edits and cross-read both directories."""
import os
import sys
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..'))
import limit
import json
import random
import resource
import subprocess
from pathlib import Path

root, cpp = map(Path, sys.argv[1:3])
seed, count = map(int, sys.argv[3:])
rust = Path("target/release/examples/presets_replay")
resource.setrlimit(resource.RLIMIT_AS, (4000000 * 1024,) * 2)
rng = random.Random(seed)
names = {}
cases = []
for i in range(count):
    op = rng.choice(["save", "select", "rename", "delete", "edit"]) if names else "save"
    name = rng.choice(sorted(names)) if names else None
    if op == "select":
        cases.append([op, rng.choice([name, name + " * " + rng.choice(names[name])])])
    elif op == "delete":
        cases.append([op, name])
        del names[name]
    else:
        new = name if op == "edit" else f"Lab {i}"
        presets = rng.choices(["Alpha", "Beta", "Ω 0.4", "C;D"], k=rng.randint(1, 5))
        row = ["save", new, presets, f"host-{i}.invalid"]
        if op == "rename":
            row.append(name)
            del names[name]
        names[new] = presets
        cases.append(row)

def replay(exe, folder, label, rows):
    home = root / folder
    (home / "physical_printer").mkdir(parents=True, exist_ok=True)
    data = "".join(json.dumps(row) + "\n" for row in rows).encode()
    subprocess.run([exe, home, root / label, "physical"], input=data,
                   env=dict(os.environ, HOME=str(home)), check=True)

replay(cpp, "original", "cpp", cases)
replay(rust, "port", "rust", cases)
subprocess.run(["cmp", root/"cpp", root/"rust"], check=True)
for folder in ("original", "port"):
    files = {p.stem for p in (root/folder/"physical_printer").glob("*.json")}
    if files != set(names):
        raise ValueError((folder, files, names))
    rows = [["select", name] for name in sorted(names)] or [["select", "missing"]]
    replay(cpp, folder, "read-cpp", rows)
    replay(rust, folder, "read-rust", rows)
    subprocess.run(["cmp", root/"read-cpp", root/"read-rust"], check=True)
print(seed, count, "physical printer operations identical,", len(names), "printers cross-read")
