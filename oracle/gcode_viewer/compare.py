"""Compare binary streams including C++ GL uploads. Run from repository root."""
import os
import random
import subprocess
import sys
import tempfile
from pathlib import Path

os.environ.setdefault("ORCA_MEMORY", "4G")
sys.path.insert(0, "oracle")
import limit  # noqa: F401, E402

oracle, seed, count = sys.argv[1:]
rng = random.Random(int(seed))
root = Path.home() / ".local/share/orcaslicer-rs"
corpus = Path.home() / ".cache/orcaslicer-rs/export/e2e"
files = sorted(corpus.glob("*/plate_1.gcode"))
resources = root / "release/squashfs-root/resources"
failures = 0
with tempfile.TemporaryDirectory(prefix="viewer-") as tmp:
    for case in range(2 * int(count)):
        if case % 2:
            path = rng.choice(files)
        else:
            path = Path(tmp) / "random.gcode"
            with path.open("w") as f:
                print("G90\nM83\nM104 S210", file=f)
                for layer in range(rng.randint(1, 8)):
                    print(f"; CHANGE_LAYER\nG1 Z{(layer+1)/5} F900", file=f)
                    for _ in range(rng.randint(3, 30)):
                        print(rng.choice(["; FEATURE: Outer wall", "; FEATURE: Inner wall", "; FEATURE: Sparse infill",
                                          "G1 E-0.4", "G1 E0.4", "M106 S127", "; PAUSE_PRINT"]), file=f)
                        e = rng.choice(["", " E0.5", " E1.33"])
                        print(f"G1 X{rng.randrange(100)} Y{rng.randrange(100)}{e} F{rng.randrange(300,6000)}", file=f)
        commands = "".join(f"{v} {rng.getrandbits(20)} {rng.getrandbits(10)} {rng.randrange(300)} "
                           f"{rng.randrange(300)} {rng.randrange(30)} {rng.choice([rng.randrange(200),4294967295])}\n"
                           for v in rng.sample(range(17), 17)).encode()
        with tempfile.TemporaryFile() as ref, tempfile.TemporaryFile() as rust:
            subprocess.run([oracle, resources, path], input=commands, stdout=ref, check=True)
            subprocess.run([Path(os.environ.get("CARGO_TARGET_DIR","target"))/"release/examples/viewer_replay", path, "obj"], input=commands, stdout=rust, check=True)
            ref.seek(0)
            rust.seek(0)
            offset = 0
            while True:
                a, b = ref.read(65536), rust.read(65536)
                if a != b:
                    i = next((j for j, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b)))
                    print(case, path, offset + i, a[i:i+8].hex(), b[i:i+8].hex(), flush=True)
                    failures += 1
                    break
                if not a:
                    break
                offset += len(a)
print(f"{2*int(count)-failures}/{2*int(count)} identical, seed {seed}, 17 settings per file")
sys.exit(bool(failures))
