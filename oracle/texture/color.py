"""Compare distance bits, palette order and every nearest-center label."""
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
    k = 0 if i % 3 == 0 else rng.randint(1, 32)
    pool = [rng.randbytes(3) for _ in range(rng.randint(1, 130))]
    data = rng.choices(pool, k=rng.randint(2, 200))
    if mode == ['split']:
        xyz = [rng.randint(1, 200) for _ in range(3)]
        data = rng.choices(pool, k=4)
        rows.append(' '.join(map(str, [k, *xyz, *b''.join(data)])) + '\n')
        continue
    rows.append(' '.join(map(str, [k, len(data), *b''.join(data)])) + '\n')


def run(exe):
    p = subprocess.run([exe], input=''.join(rows), text=True, capture_output=True, check=True, timeout=180)
    answers = [line for line in p.stdout.splitlines() if line.startswith('@')]
    assert len(answers) == len(rows)
    return answers


a, b = run(cpp), run('target/release/examples/color_split' if mode == ['split'] else 'target/release/examples/color')
wrong = [i for i in range(len(a)) if a[i] != b[i]]
for i in wrong[:3]:
    print(i, a[i][:100], b[i][:100])
print(len(a) - len(wrong), 'of', len(a), 'identical')
sys.exit(bool(wrong))
