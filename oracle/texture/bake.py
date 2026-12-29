"""Compare all float bits, face lineage and safety cap on random tetrahedra."""
import random
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import limit

cpp, seed, count, *mode = sys.argv[1:]
rng = random.Random(int(seed))
rows = []
for i in range(int(count)):
    values = [rng.randint(-1, 15), rng.choice([4, 12, 100, 640]), i % 2, rng.randint(1, 18)]
    values.extend(rng.randint(-20, 20) for _ in range(12))
    rows.append(" ".join(map(str, values)) + "\n")


def run(exe):
    result = subprocess.run([exe, *mode], input="".join(rows), text=True, capture_output=True, check=True, timeout=180)
    answers = [line for line in result.stdout.splitlines() if line.startswith("@")]
    assert len(answers) == len(rows)
    return answers


a, b = run(cpp), run("target/release/examples/bake_replay")
wrong = [i for i in range(len(rows)) if a[i] != b[i]]
for i in wrong[:3]:
    j = next((k for k, pair in enumerate(zip(a[i], b[i])) if pair[0] != pair[1]), 0)
    print(i, rows[i], j, a[i][j:j+60], b[i][j:j+60])
print(len(a) - len(wrong), "of", len(a), "identical")
sys.exit(bool(wrong))
