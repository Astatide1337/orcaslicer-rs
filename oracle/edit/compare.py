import os, subprocess, sys
from pathlib import Path
sys.path.insert(0, "oracle")
import limit

work, seed, count, name, *options = sys.argv[1:]
generator = "cases" if name == "cut" else name
cases = subprocess.check_output([sys.executable, f"oracle/edit/{generator}.py", seed, count, *options])
ref = Path(work) / name
exe = Path(os.environ.get("CARGO_TARGET_DIR", "target")) / f"release/examples/{name}_replay"
expected = subprocess.check_output([ref], input=cases)
for program in (ref, exe):
    actual = subprocess.check_output([program], input=cases)
    if actual != expected:
        from itertools import zip_longest
        for i, (a, b) in enumerate(zip_longest(expected.splitlines(), actual.splitlines())):
            if a != b:
                sys.exit(f"{program} differs at {i}: {cases.splitlines()[i]}")
        sys.exit(f"{program} differs in line endings")
print(f"{name} seed {seed}: two C++ runs and Rust matched all {len(cases.splitlines())} requests")
