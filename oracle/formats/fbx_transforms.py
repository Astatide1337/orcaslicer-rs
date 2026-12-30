"""Exact reference model dumps for FBX transforms on meshes and parent nodes."""
import random
import sys
import tempfile
from pathlib import Path

from compare import dump
from scenes import fbx


def properties(order, angles, pivots, extra=False):
    values = [('P', ['RotationOrder', 'enum', '', '', ('enum', order)], [])]
    for name, vector in [('Lcl Rotation', angles), ('Lcl Scaling', [1.325, 2.87, 0.42])]:
        values.append(('P', [name, name, '', 'A', *vector], []))
    if pivots:
        for name, vector in [('RotationPivot', [1., 3.6, 4.9]), ('RotationOffset', [-2., 0., 4.9]),
                             ('ScalingPivot', [-0.9, 7.1, 2.]), ('ScalingOffset', [0., 2.67, 0.])]:
            values.append(('P', [name, 'Vector3D', 'Vector', '', *vector], []))
    if extra:
        for name, vector in [('PreRotation', [17., 43., 11.]), ('PostRotation', [12.7, -6.4, 89.05])]:
            values.append(('P', [name, 'Vector3D', 'Vector', '', *vector], []))
    return values


def geometric(mask):
    components = [('GeometricTranslation', [3.75, -7.5, 2.25]),
                  ('GeometricRotation', [-21.4, 30., 66.36]),
                  ('GeometricScaling', [0.85, 2.7, 1.13])]
    return [('P', [name, 'Vector3D', 'Vector', '', *values], [])
            for i, (name, values) in enumerate(components) if mask & (1 << i)]


def compare(reference, rust):
    rng = random.Random(1229)
    same = count = 0
    with tempfile.TemporaryDirectory() as folder:
        path = Path(folder) / 'order.fbx'
        for n in range(64 + 6 + 21 + 1):
            angles = [[17., 33., -63.], [0.0001, 0., 0.], [90., 0., 270.]]
            rotation = angles[n] if n < len(angles) else [rng.uniform(-360, 360) for _ in range(3)]
            for order in range(7):
                transforms = {2: properties(order, rotation, n % 2, n >= 32)}
                if n % 4 >= 2:
                    transforms[3] = properties((order + 1) % 7, [13., 23., 42.], n % 2)
                if 64 <= n < 70:
                    props = properties(order, rotation, True, True)
                    transforms[2] = props[:3] + [props[3 + n - 64]]
                elif n == 91:
                    # The post-rotation inverse's bottom-right element rounds away from 1.
                    transforms[2][-1] = ('P', ['PostRotation', 'Vector3D', 'Vector', '', -21.4, 30., 66.36], [])
                elif n >= 70:
                    # Mesh only, parent only, and both. Parents must undo the
                    # geometric components before passing a transform to children.
                    mode, index = divmod(n - 70, 7)
                    if mode != 1:
                        transforms[2] += geometric(index + 1)
                    if mode != 0:
                        transforms.setdefault(3, []).extend(geometric(index + 1))
                path.write_bytes(fbx(rng, bool(n & 4), bool(n & 8), transforms))
                a, b = (dump(exe, path, 'assimp') for exe in (reference, rust))
                count += 1
                if a.startswith(b'@model 1\n') and a == b:
                    same += 1
                else:
                    print('mismatch', n, order, a[:40], b[:40])
    print(f'{same} of {count} identical FBX models')
    return same == count


if __name__ == '__main__':
    sys.exit(not compare(*sys.argv[1:]))
