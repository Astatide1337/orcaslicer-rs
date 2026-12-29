"""Compare plane trims in STEP, including damaged Part 21 records."""
import random
import sys
import tempfile
from pathlib import Path
from compare import dump, ref, rust


def compare(cpp, seed, count):
    template = (ref / 'tests/data/surface_model_geometric_set.step').read_text()
    rng = random.Random(seed)
    same = errors = 0
    with tempfile.TemporaryDirectory() as folder:
        for n in range(count):
            path = Path(folder) / 'plane.step'
            x, y, z = (rng.randrange(1, 100) for _ in range(3))
            data = template.replace('0.,10.,0.,10.', f'0.,{x}.,0.,{y}.').replace('(0.,0.,10.)', f'(0.,0.,{z}.)')
            if n % 5 == 4:
                data = data[:rng.randrange(len(data))]
            path.write_text(data)
            a, b = (dump(exe, path, 'step') for exe in (cpp, rust))
            if a != b:
                print('mismatch', n, a[:80], b[:80])
            same += a == b
            errors += a.startswith(b'@error')
    print(f'{same} of {count} identical, {errors} reference errors')
    return same != count


if __name__ == '__main__':
    sys.exit(compare(sys.argv[1], int(sys.argv[2]), int(sys.argv[3])))
