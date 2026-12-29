"""Compare the original merge step in isolation, including random support slices."""
from zipfile import ZipFile
import re
import os
from pathlib import Path
import random
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import limit

work = Path(sys.argv[1])
seed, count = map(int, sys.argv[2:4])
rng = random.Random(seed)
cpus = sorted(os.sched_getaffinity(0))
replay = Path(os.environ.get("CARGO_TARGET_DIR", "target")) / "release/examples/sla_statistics"


def run(jobs, threads=1):
    # The upstream locale initialization waits for all CPUs in the affinity mask.
    mask = ",".join(map(str, cpus[:threads]))
    subprocess.run(["taskset", "-c", mask, work / "job", str(threads), work / "input", work / "answer"],
                   input=jobs, text=True, check=True, timeout=120)
    return (work / "input").read_bytes(), (work / "answer").read_bytes()


def compare(pair):
    data, expected = pair
    actual = subprocess.check_output([replay], input=data)
    if actual != expected:
        index = next((i for i, (a, b) in enumerate(zip(actual, expected)) if a != b),
                     min(len(actual), len(expected)))
        raise SystemExit(f"merge mismatch at {index}: {actual[index:index+80]} vs {expected[index:index+80]}")


for flags in ("0 0", "0 1", "1 1"):
    case = f"10 10 3 50 5 8 15 10 10 {flags}\n"
    for threads in (1, 2):
        runs = [run(case, threads) for _ in range(3)]
        print(flags, threads, "workers, distinct inputs", len({p[0] for p in runs}),
              "distinct results", len({p[1] for p in runs}), flush=True)
        if threads == 1:
            for pair in runs:
                compare(pair)

jobs = []
for i in range(count):
    values = [rng.uniform(3, 18), rng.uniform(3, 18), rng.uniform(1, 6),
              rng.uniform(0, 4), rng.uniform(1, 8), rng.uniform(8, 15),
              rng.uniform(5, 30), rng.uniform(2, 12), rng.randint(3, 20),
              int(i % 8 == 7), int(i % 3 == 1)]
    jobs.append(" ".join(map(str, values)) + "\n")
for start in range(0, count, 8):
    pair = run("".join(jobs[start:start+8]))
    compare(pair)
    if start == 0 and "generate" in sys.argv:
        for name, data in zip(("jobs", "stats"), pair):
            Path(f"crates/sla/tests/{name}.txt").write_bytes(b"".join(data.splitlines(True)[:2]))
print(f"{count} jobs, seed {seed}: merged polygons, layer counts, material and times identical")

# The original embeds wall time in config.ini. Give Rust that creation instant,
# then compare every entry in order, including both INIs and compressed PNGs.

for i, case in enumerate(jobs[:16]):
    suffix = ".sl1s" if i % 2 else ".sl1"
    original, rust = (work / (name + suffix) for name in ("original", "rust"))
    command = ["taskset", "-c", str(cpus[0]), work / "job", "1"]
    subprocess.run([*command, work / "input", work / "answer", original],
                   input=case, text=True, check=True, timeout=60, env=dict(os.environ, SLA_VARIANT=str(i)))
    data = (work / "input").read_bytes()
    with ZipFile(original) as source:
        timestamp = re.search(rb"fileCreationTimestamp = (.*)", source.read("config.ini"))[1].decode()
        mesh = subprocess.check_output([replay, original, timestamp, rust], input=data)
        with ZipFile(rust) as result:
            if source.namelist() != result.namelist():
                raise SystemExit(f"archive {i}: different entries")
            for name in source.namelist():
                if source.read(name) != result.read(name):
                    raise SystemExit(f"archive {i}: different {name}")
    imported = subprocess.check_output([*command, original])
    expected = imported.split(b"PROFILE\n")[0]
    if mesh != expected:
        (work / "mesh-rust").write_bytes(mesh)
        (work / "mesh-cpp").write_bytes(expected)
        raise SystemExit(f"archive {i}: mesh mismatch, {len(mesh)} vs {len(expected)} bytes")
    if imported != subprocess.check_output([*command, rust]):
        raise SystemExit(f"archive {i}: original importer returned different profiles or meshes")
    if i == 0 and "generate" in sys.argv:
        Path("crates/sla/tests/mesh.txt").write_bytes(expected)
        Path("crates/sla/tests/original.sl1").write_bytes(original.read_bytes())
        Path("crates/sla/tests/original.txt").write_bytes(data)
print(f"{min(count,16)} archives: every entry identical, Rust and C++ meshes identical, C++ reimport identical")
