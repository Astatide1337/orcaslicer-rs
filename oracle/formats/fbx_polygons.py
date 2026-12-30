"""Compare mixed triangle/polygon FBX pyramids, including reflex corners and mirrored imports."""
import math
import random
import sys
import tempfile
from pathlib import Path

from compare import dump
from materials import make


def pyramid(template, xy, shift, mirror, axis=0):
    n = len(xy)
    vertices = [v for x, y in xy for v in (x, y, 0)] + [4, 4, 10]
    vertices = [vertices[i + (j + axis) % 3] for i in range(0, len(vertices), 3) for j in range(3)]
    base = [(shift - i) % n for i in range(n)]
    indices = base[:-1] + [~base[-1]]
    for i in range(n):
        indices.extend([i, (i + 1) % n, ~n])
    scale = '-1,2,1' if mirror else '1,1,1'
    template = (template.replace('UVIndex: *12', 'UVIndex: *16')
                .replace('0,2,1,0,1,3,1,2,3,2,0,3', '0,1,2,3,0,1,2,1,2,3,2,3,0,3,0,1')
                .replace('Materials: *4', 'Materials: *5')
                .replace('a: 1,0,0,1\n', 'a: 1,0,0,1,0\n'))
    return (template.replace('Vertices: *12', f'Vertices: *{len(vertices)}')
            .replace('0,0,0,10,0,0,0,10,0,0,0,10', ','.join(map(str, vertices)))
            .replace('PolygonVertexIndex: *12', f'PolygonVertexIndex: *{len(indices)}')
            .replace('0,2,-2,0,1,-4,1,2,-4,2,0,-4', ','.join(map(str, indices)))
            .replace('Properties70:  {', 'Properties70:  {\n            P: "Lcl Scaling", "Lcl Scaling", "", "A",' + scale))


def compare(cpp, rust):
    fixture = Path(__file__).resolve().parents[2] / 'crates/project/examples/fixtures/test.fbx'
    template = fixture.read_text()
    same = 0
    rng = random.Random(811)
    with tempfile.TemporaryDirectory() as folder:
        path = Path(folder) / 'pyramid.fbx'
        for opposite in [(10, 10), (2, 3), (7, 2), (12, 9)]:
            for shift in range(4):
                for mirror in (False, True):
                    path.write_text(pyramid(template, [(0, 0), (10, 0), opposite, (0, 10)], shift, mirror))
                    a, b = (dump(exe, path, 'assimp') for exe in (cpp, rust))
                    if a.startswith(b'@model 1\n') and a == b:
                        same += 1
                    else:
                        print('mismatch', opposite, shift, mirror, a[:40], b[:40])
        for case in range(16):
            make(path, rng, case)
            path.write_text(pyramid(path.read_text(), [(0, 0), (10, 0), (2, 3), (0, 10)], case // 4, False))
            for mode in ['scene', 'scene-paint']:
                a, b = (dump(exe, path, mode) for exe in (cpp, rust))
                if a.count(b'@f ') == 6 and a == b:
                    same += 1
                else:
                    print('material mismatch', case, mode, a[:40], b[:40])
        for n in [5, 6, 7, 8, 12, 19]:
            for concave in (False, True):
                xy = []
                for i in range(n):
                    angle = math.tau * i / n
                    radius = 3 if concave and i % 2 else 10
                    xy.append((round(radius * math.cos(angle), 5), round(radius * math.sin(angle), 5)))
                for axis in range(3):
                    for mirror in (False, True):
                        path.write_text(pyramid(template, xy, n // 3, mirror, axis))
                        a, b = (dump(exe, path, 'assimp') for exe in (cpp, rust))
                        if a.count(b'@f ') == 2 * n - 2 and a == b:
                            same += 1
                        else:
                            print('polygon mismatch', n, concave, axis, mirror, a[:40], b[:40])
        for extra in ['0,-2,', '-1,', '0,-2,-1,']:
            size = 12 + extra.count(',')
            path.write_text(template.replace('VertexIndex: *12', f'VertexIndex: *{size}')
                            .replace('a: 0,2,-2,', 'a: ' + extra + '0,2,-2,'))
            a, b = (dump(exe, path, 'assimp') for exe in (cpp, rust))
            if a.count(b'@f ') == 4 and a == b:
                same += 1
            else:
                print('loose primitive mismatch', extra)
    print(f'{same} of 139 identical FBX polygon dumps')
    return same == 139


if __name__ == '__main__':
    sys.exit(not compare(*sys.argv[1:]))
