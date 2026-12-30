"""SEED COUNT [crossing|special [REFERENCE BOOLEAN_REPLAY]]

crossing checks closed meshes and volume bounds. special compares exact
bytes for the U in both orders, a tube, two open sphere placements and COUNT random
box/torus pairs. Each pair exercises all three mcut operations.
"""

import random
import struct
import subprocess
import sys

from math import cos, sin, pi
from itertools import chain


rng = random.Random(int(sys.argv[1]))


def solid(kind):
    if kind == 0:
        return (
            [
                (1, 1, -1),
                (1, -1, -1),
                (-1, -1, -1),
                (-1, 1, -1),
                (1, 1, 1),
                (-1, 1, 1),
                (-1, -1, 1),
                (1, -1, 1),
            ],
            [
                (0, 1, 2),
                (0, 2, 3),
                (4, 5, 6),
                (4, 6, 7),
                (0, 4, 7),
                (0, 7, 1),
                (1, 7, 6),
                (1, 6, 2),
                (2, 6, 5),
                (2, 5, 3),
                (4, 0, 3),
                (4, 3, 5),
            ],
        )
    n = 12
    points = [(0, 0, -1), (0, 0, 1)]
    faces = []
    rings = (
        [(-1, 1), (1, 1)]
        if kind == 1
        else [(sin(i * pi / 6), cos(i * pi / 6)) for i in range(-2, 3)]
    )
    for k, (z, r) in enumerate(rings):
        for i in range(n):
            points.append((r * cos(2 * pi * i / n), r * sin(2 * pi * i / n), z))
            a, b = 2 + k * n + i, 2 + k * n + (i + 1) % n
            if k == 0:
                faces.append((0, b, a))
            else:
                faces.extend([(a - n, b - n, b), (a - n, b, a)])
            if k == len(rings) - 1:
                faces.append((1, a, b))
    return points, faces


def positioned(mesh, scale, offset=(0, 0, 0), angles=()):
    points, faces = mesh
    vertices = []
    for x, y, z in points:
        for t in angles:
            x, y, z = y * cos(t) - z * sin(t), y * sin(t) + z * cos(t), x
        vertices.extend(s * v + d for s, v, d in zip(scale, (x, y, z), offset))
    return [len(points), len(faces), *vertices, *chain.from_iterable(faces)]


def operand(kind, offset):
    angles = [rng.uniform(-pi, pi) for _ in range(3)]
    return positioned(solid(kind), [10] * 3, offset, angles)


# Each f32 is a multiple of 2**-149. Accumulate six times the volume in
# integer units so order and floating point summation cannot hide errors.
def units(x):
    numerator, denominator = x.as_integer_ratio()
    return (numerator << 149) // denominator


def volume(fields, decode):
    nv, nf = int(next(fields)), int(next(fields))
    vertices = [tuple(units(decode(next(fields))) for _ in range(3)) for _ in range(nv)]
    links = [{} for _ in vertices]
    total = 0
    rounding = 0

    # Half an f32 spacing in the integer units above, rounded up for
    # subnormals. Bound each determinant product independently.
    def upper(x):
        return abs(x) + (1 << max(0, abs(x).bit_length() - 25))

    for _ in range(nf):
        face = [int(next(fields)) for _ in range(3)]
        assert len(set(face)) == 3 and min(face) >= 0 and max(face) < nv
        a, b, c = (vertices[v] for v in face)
        for i, j, k in [(0, 1, 2), (1, 2, 0), (2, 0, 1)]:
            total += a[i] * (b[j] * c[k] - b[k] * c[j])
            for x, y, z in [(a[i], b[j], c[k]), (a[i], b[k], c[j])]:
                rounding += upper(x) * upper(y) * upper(z) - abs(x * y * z)
        for i, v in enumerate(face):
            x, y = face[(i + 1) % 3], face[(i + 2) % 3]
            assert x not in links[v], "repeated directed edge"
            links[v][x] = y
    for link in links:
        # One cycle per vertex rules out both open edges and pinched fans.
        assert link
        start = v = next(iter(link))
        while v in link:
            v = link.pop(v)
        assert v == start and not link, "non-manifold vertex"
    assert total > 0
    return total, rounding


def check_exact(cases, reference, replay):
    data = ("\n".join(cases) + "\n").encode()
    notice = b"NOTE: MCUT is copyrighted and may not be sold or included in commercial products without a license.\n"
    expected = subprocess.check_output([reference], input=data).replace(notice, b"")
    actual = subprocess.check_output([replay], input=data)
    results = actual.splitlines(keepends=True)
    assert len(results) == len(cases) == len(expected.splitlines())
    mismatches = [
        i
        for i, (a, b) in enumerate(zip(results, expected.splitlines(keepends=True)))
        if a != b
    ]
    print(
        f"seed {sys.argv[1]}: {len(cases) - len(mismatches)}/{len(cases)} exact, differing rows {mismatches}"
    )
    assert expected == actual
    return results


def check(cases, reference, replay):
    results = check_exact(cases, reference, replay)
    residuals = []
    for i in range(0, len(cases), 3):
        fields = iter(cases[i].split()[2:])

        def f32(x):
            return struct.unpack("f", struct.pack("f", float(x)))[0]

        source = volume(fields, f32)[0] + volume(fields, f32)[0]
        outputs = []
        for row in results[i : i + 3]:
            fields = iter(row.split())
            outputs.append(
                volume(
                    fields,
                    lambda x: struct.unpack("!f", int(x, 16).to_bytes(4, "big"))[0],
                )
            )
            assert list(fields) == [b"end"]
        residuals.append(abs(source - outputs[0][0] - outputs[2][0]))
        assert residuals[-1] <= outputs[0][1] + outputs[2][1], (
            "volume discrepancy exceeds f32 rounding bound"
        )
    print(
        f"{len(results)} closed manifold outputs, {residuals.count(0)}/{len(residuals)} exact volume identities, "
        f"max absolute residual {max(residuals) / (6 << 447):.12g} mm^3, all within f32 rounding bounds"
    )


def revolved(profile, n):
    points, faces = [], []
    m = len(profile)
    for i in range(n):
        angle = 2 * pi * i / n
        for j, (r, z) in enumerate(profile):
            points.append((r * cos(angle), r * sin(angle), z))
            a, b = i * m, (i + 1) % n * m
            k = (j + 1) % m
            faces.extend([(a + j, b + j, b + k), (a + j, b + k, a + k)])
    return points, faces


def u_shape():
    # Extruded U with a single connected base below the cube's top.
    profile = [(-7, 6), (1, 6), (1, 14), (-1, 14), (-1, 8), (-5, 8), (-5, 14), (-7, 14)]
    points = [(x, y, z) for y in (4, 6) for x, z in profile]
    cap = [(0, 1, 4), (0, 4, 5), (1, 2, 3), (1, 3, 4), (0, 5, 6), (0, 6, 7)]
    faces = cap + [(a + 8, c + 8, b + 8) for a, b, c in cap]
    for i in range(8):
        j = (i + 1) % 8
        faces.extend([(i, i + 8, j + 8), (i, j + 8, j)])
    return points, faces


def special_pairs(count):
    cube = positioned(solid(0), [10] * 3)
    tool = positioned(u_shape(), [1] * 3)
    yield cube, tool
    yield tool, cube
    tube = revolved([(2, -4), (2, 4), (1, 4), (1, -4)], 8)
    yield cube, positioned(tube, [1] * 3, (-4, 5, 9))
    points, faces = solid(2)
    # At x=12 the missing triangle interrupts the cut (dispatch fallback).
    # At x=8 the same boundary lies away from the closed seam.
    for x in (12, 8):
        yield cube, positioned((points, faces[1:]), [6] * 3, (x, 1, 0), (0.3, 0.7, 0.1))
    box = positioned(solid(0), (10, 10, 3))
    torus = revolved([(1 + .35 * cos(i * pi / 4), .35 * sin(i * pi / 4)) for i in range(8)], 16)
    for _ in range(count):
        angles = [rng.uniform(-pi, pi) for _ in range(3)]
        offset = [rng.uniform(-5, 5) for _ in range(3)]
        yield box, positioned(torus, [rng.uniform(4, 9)] * 3, offset, angles)


if sys.argv[3:4] == ["special"]:
    cases = [
        " ".join(map(str, (2, op, *left, *right)))
        for left, right in special_pairs(int(sys.argv[2]))
        for op in range(3)
    ]
    if len(sys.argv) == 4:
        print(*cases, sep="\n")
    else:
        check_exact(cases, *sys.argv[4:])
    sys.exit()


if sys.argv[3:] == ["contact"]:
    for delta in [
        (4, 0, 0), (10, 0, 0), (10, 10, 0), (10, 10, 10),
        (0, 0, 0), (-10, 0, 0), (0, 5, 7), (3, 3, 3),
    ]:
        for op in range(3):
            print(0, op, *([10] * 6), *delta)
    sys.exit()


if sys.argv[3:4] == ["crossing"]:
    cases = []
    for i in range(int(sys.argv[2])):
        left = operand(i % 3, [0] * 3)
        right = operand(
            (i // 3) % 3, [rng.uniform(8, 13), rng.uniform(-4, 4), rng.uniform(-4, 4)]
        )
        for op in range(3):
            cases.append(" ".join(map(str, (2, op, *left, *right))))
    if len(sys.argv) == 4:
        print(*cases, sep="\n")
    else:
        check(cases, *sys.argv[4:])
    sys.exit()

for i in range(int(sys.argv[2])):
    outer = [rng.uniform(10, 60) for _ in range(3)]
    inner = [rng.uniform(1, 6) for _ in range(3)]
    delta = [rng.uniform(0.2, a - b - 0.2) for a, b in zip(outer, inner)]
    if i % 3 == 0:
        delta[0] += outer[0]
    if i % 3 == 2:
        outer, inner = inner, outer
        delta = [-v for v in delta]
    if len(sys.argv) > 3:
        delta = [a - b * 0.4 for a, b in zip(outer, inner)]
    for backend in range(2):
        for op in range(3):
            print(backend, op, *outer, *inner, *delta)
