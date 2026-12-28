"""After run.sh and cargo build --release -p orca-gcode --example filters_replay --example processor_replay."""
import os
from pathlib import Path
import statistics
import subprocess
import sys
import time

cache = Path(os.environ.get("ORCA_ORACLE_CACHE", Path.home() / ".cache/orcaslicer-rs"))
target = Path(os.environ.get("CARGO_TARGET_DIR", "target"))
data = sys.stdin.buffer.read() * 24
for mode in ["pressure", "cooling", "fan", "bench"]:
    outputs = []
    kind = "processor" if mode == "bench" else "filters"
    for exe in [cache / "gcode" / kind, target / f"release/examples/{kind}_replay"]:
        args = [exe, mode]
        if kind == "filters" or exe.name == "processor":
            args.append("1")
        samples = []
        for _ in range(3):
            start = time.perf_counter()
            output = subprocess.run(args, input=data, stdout=subprocess.PIPE, check=True).stdout
            samples.append(time.perf_counter() - start)
        outputs.append(output)
        print(mode, exe, len(data), len(output), statistics.median(samples), flush=True)
    if outputs[0] != outputs[1]:
        sys.exit(f"{mode} output differs")
