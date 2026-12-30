"""Compare pattern recipes, reported volumes and ordered display triangles to the original."""
from pathlib import Path
import random
import struct
import subprocess
import sys
import tempfile


def cases():
    for count in range(2, 10):
        for axis, width in enumerate((20, 10)):
            for spacing in range(1, width + 1):
                for sign in (-1, 1):
                    yield 20, 10, 5, count, axis, sign * spacing
    for axis, width in enumerate((20, 10)):
        for sign in (-1, 1):
            for spacing in (width, width / 2, width / 3):
                yield 20, 10, -5, 3, axis, sign * spacing
            for gap in (-5e-8, 5e-8):
                yield 20, 10, 5, 3, axis, sign * (width + gap)
    rng = random.Random(174)
    for i in range(192):
        count = rng.randint(2, 9)
        axis = i % 2
        scale = (1., .5, .1)[i // 64]
        dims = [scale * rng.randint(4, 48) for _ in range(3)]
        step = rng.choice([-1, 1]) * scale * rng.randint(1, round(dims[axis] / scale))
        yield *dims, count, axis, step


def compare(ref, rust, case, directory):
    recipe = directory / 'pattern.bin'
    mesh = directory / 'pattern.stl'
    recipe.unlink(missing_ok=True)
    mesh.unlink(missing_ok=True)
    actual = subprocess.check_output([rust, '--pattern', *map(str, case), recipe])
    # The original also rejects any recipe which cannot reserialize byte-for-byte.
    features, bodies, volume = subprocess.check_output([ref, recipe, mesh]).split()
    if (features, bodies) != (b'3', b'1'):
        raise ValueError((features, bodies))
    data = mesh.read_bytes()
    count, = struct.unpack_from('<I', data, 80)
    if not count or len(data) != 84 + 50 * count:
        raise ValueError('invalid reference STL')
    points = b''.join(data[i + 12:i + 48] for i in range(84, len(data), 50))
    return actual[:8] == struct.pack('<d', float(volume)), actual[8:] == points


if __name__ == '__main__':
    volumes = triangles = exact = total = 0
    with tempfile.TemporaryDirectory() as tmp:
        for case in cases():
            mass, mesh = compare(sys.argv[1], sys.argv[2], case, Path(tmp))
            total += 1
            volumes += mass
            triangles += mesh
            exact += mass and mesh
            if not (mass and mesh):
                print(case, 'volume', mass, 'ordered triangles', mesh, flush=True)
    print(f'{total} rows, {volumes} volumes, {triangles} meshes, {exact} exact')
    if total != 692 or exact != total:
        sys.exit(1)
