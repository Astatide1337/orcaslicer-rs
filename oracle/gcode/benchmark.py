"""After run.sh and cargo build --release -p orca-gcode --example filters_replay."""
import os
from pathlib import Path
import statistics
import subprocess
import sys
import time

cache = Path(os.environ.get("ORCA_ORACLE_CACHE", Path.home() / ".cache/orcaslicer-rs"))
target = Path(os.environ.get("CARGO_TARGET_DIR", "target"))
data = sys.stdin.buffer.read() * 24
for mode in ["pressure", "cooling", "fan"]:
    outputs = []
    for exe in [cache / "gcode/filters", target / "release/examples/filters_replay"]:
        samples = []
        for _ in range(3):
            start = time.perf_counter()
            output = subprocess.run([exe, mode, "1"], input=data, stdout=subprocess.PIPE, check=True).stdout
            samples.append(time.perf_counter() - start)
        outputs.append(output)
        print(mode, exe, len(data), len(output), statistics.median(samples), flush=True)
    if outputs[0] != outputs[1]:
        sys.exit(f"{mode} output differs")
