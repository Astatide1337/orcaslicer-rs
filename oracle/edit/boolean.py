"""SEED COUNT [crossing [REFERENCE BOOLEAN_REPLAY]]"""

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


def operand(kind, offset):
    points, faces = solid(kind)
    angles = [rng.uniform(-pi, pi) for _ in range(3)]
    vertices = []
    for p in points:
        x, y, z = p
        for t in angles:
            x, y, z = y * cos(t) - z * sin(t), y * sin(t) + z * cos(t), x
        vertices.extend(10 * v + d for v, d in zip((x, y, z), offset))
    return [len(points), len(faces), *vertices, *chain.from_iterable(faces)]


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


def check(cases, reference, replay):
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
    assert expected == actual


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
