"""solids.py CPP GENERATOR SEED COUNT generates STEP solids using the pinned OCCT."""
import random
import subprocess
import sys
import tempfile
from pathlib import Path
from compare import dump, rust
from tessellation import summary

cpp, generator, seed, count = sys.argv[1:]
rng = random.Random(int(seed))
different = 0
with tempfile.TemporaryDirectory() as root:
    for shape in ('box', 'assembly', 'cylinder', 'cone', 'sphere', 'torus'):
        for n in range(int(count)):
            path = Path(root) / f'{shape}.step'
            args = [rng.uniform(3, 10), rng.uniform(1, 2), rng.uniform(5, 20)]
            subprocess.run([generator, path, shape, *map(str, args)], check=True,
                           stdout=subprocess.DEVNULL, timeout=30)
            a, b = (dump(exe, path, 'step') for exe in (cpp, rust))
            assert a.count(b'@f ') > 0
            different += a != b
            print(shape, n, summary(a), summary(b), 'identical', a == b)
print(f'{different} of {6*int(count)} different')
sys.exit(bool(different))
