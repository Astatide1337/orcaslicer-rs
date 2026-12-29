"""compare.py CPP SEED COUNT compares complete model dumps in fresh processes."""
import os
import sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)) + '/..')
import limit
import random
import struct
import zlib
import subprocess
import tempfile
from pathlib import Path

ref = Path.home() / '.local/share/orcaslicer-rs/reference'
rust = 'target/release/examples/project_replay'


def dump(exe, path, mode):
    p = subprocess.run([exe, mode], input=f'{path}\n'.encode(), capture_output=True, timeout=30, check=True)
    records = [line for line in p.stdout.splitlines() if line.startswith(b'@')]
    assert records, (path, p.stderr[-300:])
    return p.stdout[p.stdout.index(records[0]):]


def image(seed):
    rng = random.Random(seed)
    def chunk(tag, data):
        return struct.pack('>I',len(data)) + tag + data + struct.pack('>I',zlib.crc32(tag + data))
    header = struct.pack('>IIBBBBB', 7, 5, 8, 2, 0, 0, 0)
    rows = b''.join(b'\0' + rng.randbytes(21) for _ in range(5))
    return b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR',header) + chunk(b'IDAT',zlib.compress(rows)) + chunk(b'IEND',b'')


def sample(root, rng, n):
    path = root / 'cube.obj'
    lines = (ref / 'tests/data/20mm_cube.obj').read_text().splitlines()
    colors = [' '.join(str(rng.random()) for _ in range(3)) for _ in range(rng.randint(1, 8))]
    if n % 3 == 0:
        lines = [line + ' ' + rng.choice(colors) if line.startswith('v ') else line for line in lines]
    else:
        mtl = root / 'colors.mtl'
        (root / 'sample.png').write_bytes(image(n))
        coords = random.Random(f'uv {n}')
        uv = [f'vt {coords.uniform(-2,2)} {coords.uniform(-2,2)}' for _ in range(3)]
        texture = 'map_Kd sample.png\n' if n % 3 == 2 else ''
        mtl.write_text(''.join(f'newmtl c{i}\nKd {c}\n{texture}' for i, c in enumerate(colors)))
        lines = [f'mtllib {mtl.name}', *uv] + [
            f'usemtl c{rng.randrange(len(colors))}\n' + 'f ' + ' '.join(f'{v}/{j+1}' for j,v in enumerate(line.split()[1:]))
            if line.startswith('f ') else line for line in lines]
    if n % 5 == 4:
        lines = lines[:rng.randrange(len(lines))]
    path.write_text('\n'.join(lines) + '\n')
    return path


def main(cpp, seed, count):
    total = errors = failures = 0
    def check(path, mode):
        nonlocal total, errors, failures
        a, b = (dump(exe, path, mode) for exe in (cpp, rust))
        total += 1
        errors += a.startswith(b'@error')
        if a != b:
            failures += 1
            i = next((i for i, (x,y) in enumerate(zip(a,b)) if x != y), min(len(a),len(b)))
            print(total, path, i, a[i:i+60], b[i:i+60])
    for sub in ('tests/data','resources'):
        for path in sorted((ref/sub).rglob('*.obj')):
            if path.stat().st_size < 1_000_000:
                check(path, 'obj')
    with tempfile.TemporaryDirectory() as folder:
        rng = random.Random(seed)
        for n in range(count):
            path = sample(Path(folder), rng, n)
            check(path, 'paint')
            if n % 3 == 2:
                check(path, 'texture')
    print(f'{total-failures} of {total} identical, {errors} reference errors')
    return bool(failures)


if __name__ == '__main__':
    sys.exit(main(sys.argv[1], int(sys.argv[2]), int(sys.argv[3])))
