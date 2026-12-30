"""Compare every label, vertex bit and ordered face with ColorUtils::smooth_region."""
import random
import subprocess
import sys


def cases(seed, sizes, rotate):
    rng = random.Random(seed)
    for shape in ('flat', 'curved', 'folded', 'tetra'):
        for n in sizes:
            for iteration in range(10):
                if shape == 'tetra':
                    vertices = [(0, 0, 0), (1, 0, 0), (0, 1, 0), (0, 0, 1)]
                    faces = [(0, 1, 2), (0, 3, 1), (1, 3, 2), (2, 3, 0)]
                else:
                    vertices = []
                    for y in range(n):
                        for x in range(n):
                            z = 0
                            if shape == 'curved':
                                z = 0.05 * (x*x + y*y)
                            elif shape == 'folded':
                                z = 2 * max(0, x - n//2)
                            vertices.append((x + 0.125 * (y % 2), y, z))
                    faces = []
                    for y in range(n-1):
                        for x in range(n-1):
                            j = y*n + x
                            faces.extend([(j, j+1, j+n+1), (j, j+n+1, j+n)])
                if rotate:
                    faces = [f[k:] + f[:k] for f in faces for k in [rng.randrange(3)]]
                labels = [rng.randrange(1 + iteration % 4) for _ in faces]
                row = [len(vertices), len(faces), *sum(vertices, ()), *sum(faces, ()), *labels]
                for level in range(11):
                    yield ' '.join(map(str, [level, *row])) + '\n'


def compare(cpp, rust, seed, sizes, rotate):
    rows = list(cases(seed, sizes, rotate))
    data = ''.join(rows).encode()
    def run(binary):
        return subprocess.run([binary], input=data, stdout=subprocess.PIPE, check=True).stdout.splitlines(True)
    expected, actual = run(cpp), run(rust)
    if len(expected) != len(rows) or len(actual) != len(rows):
        raise SystemExit(f'expected {len(rows)} responses, got {len(expected)} and {len(actual)}')
    for i, (a, b) in enumerate(zip(expected, actual)):
        if not a.startswith(b'@1 ') or a != b:
            raise SystemExit(f'seed {seed} rotate={rotate} case {i} differs\n{rows[i]}{a!r}\n{b!r}')
    print(f'{len(rows)} exact region comparisons, seed {seed} rotate={rotate}')


if __name__ == '__main__':
    cpp, rust = sys.argv[1:]
    compare(cpp, rust, 328, [3, 5, 9], False)
    for rotate in (False, True):
        compare(cpp, rust, 731, [4, 6, 12, 17], rotate)
