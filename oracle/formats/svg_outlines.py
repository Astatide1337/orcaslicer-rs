"""svg_outlines.py CPP SEED COUNT [FILE...]: drawings as models, compared in full.

Outlines with gaps, that touch or that go back on themselves, random documents
and the given files. With CPP record it stores the answers of the program SEED."""
import math
import random
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from compare import dump, rust

here = Path(__file__).resolve()
recorded = here.parents[2] / 'crates/project/examples/fixtures/svg_outlines.txt'
touching = """M10 10H30V30H50V50H30V30H10Z
M10 10H30V30H50V50H30V30Z
M10 10H50V50H30L20 30L30 20L40 30L30 50H10Z
M10 10H30V30H10ZM30 30H45V45H30Z
M10 10H30V30H10ZM30 30V45H45V30Z
M10 10H30V30H10ZM30 10V20H40V10Z
M10 10H30V30H10ZM30 10H40V30H30Z
M10 10H50V50H10ZM10 10L30 20L20 30Z
M10 10H30V30H10ZM30 30H45V45H30ZM30 10L40 5L40 15Z
M10 10H50V50H10ZM30 30H70V60H30Z
M10 10H50V50H30V30V50H10Z
M10 10H30V30H10ZM10 10H30V30H10Z
M10 10L50 50V10L10 50Z
M10 10V30H30V10ZM30 30V45H45V30Z
M10 10L30 30V50H50V30H30Z
M30 30H50V50H30V30L10 10H30Z
M10 10L31 12L30 30L52 33L47 50ZL30 30
M5 5h20
M25 5h-20
M5 5v20
M5 5L25 25
M5 25L25 5
M5 5h20h-10
M5 5h10v10v-10h-10""".splitlines()


def gaps(seed):
    """Up to three rings, which can miss a tiny piece"""
    r = random.Random(seed)
    k, d = r.randrange(3, 7), ''
    for _ in range(r.randrange(1, 4)):
        x, y, size = r.choice([(50, 50, 45), (35, 35, 12), (65, 60, 15), (60, 30, 8)])
        angles = sorted((r.uniform(0, math.tau) for _ in range(k)), reverse=r.random() < .5)
        gap = r.randrange(k) if r.random() < .6 else -1
        for i, t in enumerate(angles):
            d += f"{'L' if i else 'M'}{x + size * math.cos(t):.2f} {y + size * math.sin(t):.2f}"
            if i and i == gap:
                d += f'l{r.uniform(-.008, .008):.4f} {r.uniform(-.008, .008):.4f}'
        d += 'Z'
    return d


def page(d):
    return f'<svg width="100mm" height="100mm" viewBox="0 0 100 100"><path d="{d}"/></svg>'


def mesh(answer):
    """FNV-1a of the lines with the parts, vertices and triangles"""
    h = 0xcbf29ce484222325
    for line in answer.splitlines():
        if line[:2] in (b'@o', b'@v', b'@f'):
            for c in line.rstrip() + b'\n':
                h = (h ^ c) * 0x100000001b3 % 2**64
    return f'{h:016x}'


def answer(exe, path):
    try:
        return dump(exe, path, 'svg')
    except (subprocess.SubprocessError, AssertionError) as e:
        return repr(type(e)).encode()


if __name__ == '__main__':
    cpp, seed, *rest = sys.argv[1:]
    record = cpp == 'record'
    if record:
        cpp, drawings = seed, touching + [gaps(i) for i in range(30)]
    else:
        seed, count = int(seed), int(rest[0])
        drawings = touching + [gaps(i) for i in range(seed, seed + count)]
    texts = [page(d) for d in drawings]
    if not record:
        made = subprocess.run([sys.executable, here.parents[1] / 'edit/svg.py', str(seed), str(count)],
                              capture_output=True, text=True, check=True).stdout
        texts += [line.split(' ', 3)[3] for line in made.splitlines()]
    with tempfile.TemporaryDirectory() as root, ThreadPoolExecutor(12) as pool:
        files = [Path(root) / f'{i}.svg' for i in range(len(texts))]
        for file, text in zip(files, texts):
            file.write_text(text)
        files += [] if record else map(Path, rest[1:])
        expected = list(pool.map(lambda f: answer(cpp, f), files))
        if record:
            recorded.write_text(''.join(f'{mesh(a)} {d}\n' for a, d in zip(expected, drawings)))
            sys.exit()
        actual = list(pool.map(lambda f: answer(rust, f), files))
        misses = [f for f, a, b in zip(files, expected, actual) if a != b]
        for f in misses[:10]:
            print(f.name, f.read_text()[:150])
        print(f'{len(files) - len(misses)} of {len(files)} identical')
        sys.exit(bool(misses))
