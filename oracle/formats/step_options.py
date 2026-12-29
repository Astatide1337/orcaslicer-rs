"""Compare STEP dialog settings on generated compounds, shells and revolved solids."""
import random
import subprocess
import sys
import tempfile
from pathlib import Path
from compare import dump, rust


def compare(cpp, generator, seed, count):
    rng = random.Random(seed)
    total = different = 0
    with tempfile.TemporaryDirectory() as root:
        for shape in ('open', 'compound', 'assembly', 'cylinder', 'sphere', 'cone', 'torus', 'flat-spline', 'spline'):
            for n in range(count):
                path = Path(root) / f'{shape}.step'
                args = [rng.uniform(3, 10), rng.uniform(1, 2), rng.uniform(5, 20)]
                subprocess.run([generator, path, shape, *map(str, args)], check=True,
                               stdout=subprocess.DEVNULL, timeout=30)
                for mode in ('step-coarse', 'step-split'):
                    a, b = (dump(exe, path, mode) for exe in (cpp, rust))
                    assert a.count(b'@f ') > 0
                    if a != b:
                        print(shape, n, mode, args, 'different', flush=True)
                        different += 1
                    total += 1
    print(f'{total - different} of {total} identical')
    return bool(different)


if __name__ == '__main__':
    sys.exit(compare(sys.argv[1], sys.argv[2], int(sys.argv[3]), int(sys.argv[4])))
