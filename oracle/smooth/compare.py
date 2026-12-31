#!/usr/bin/env python3
"""Compares Loop subdivision with the original on the STL files of the reference and on random closed meshes.

usage: oracle/smooth/compare.py ORACLE [SEED [COUNT]]
ORACLE is built with: oracle/reference_program.sh oracle/smooth/main.cpp ORACLE
"""
import math
import os
import random
import struct
import subprocess
import sys
import tempfile
from pathlib import Path


def sphere(rng, path):
    """A closed mesh with vertices of many degrees: a fan-ended tube with random radii."""
    around, high = rng.randint(3, 24), rng.randint(2, 12)
    points = [(0.0, 0.0, -10.0)]
    for h in range(high):
        for a in range(around):
            r, t = rng.uniform(1, 40), 2 * math.pi * a / around
            points.append((r * math.cos(t), r * math.sin(t), h * 3.0 + rng.uniform(-1, 1)))
    points.append((0.0, 0.0, high * 3.0 + 10))
    at = lambda h, a: 1 + h * around + a % around
    faces = [(0, at(0, a + 1), at(0, a)) for a in range(around)]
    for h in range(high - 1):
        for a in range(around):
            faces += [(at(h, a), at(h, a + 1), at(h + 1, a + 1)), (at(h, a), at(h + 1, a + 1), at(h + 1, a))]
    faces += [(len(points) - 1, at(high - 1, a), at(high - 1, a + 1)) for a in range(around)]
    with open(path, 'wb') as out:
        out.write(bytes(80) + struct.pack('<I', len(faces)))
        for f in faces:
            out.write(struct.pack('<12fH', 0, 0, 0, *[c for i in f for c in points[i]], 0))


def main():
    oracle = Path(sys.argv[1]).resolve()
    seed, count = (int(v) for v in (sys.argv[2:] + ['1', '40'][len(sys.argv) - 2:]))
    rng = random.Random(seed)
    replay = Path(os.environ.get('CARGO_TARGET_DIR', 'target'), 'release/examples/smooth_replay').resolve()
    reference = Path.home() / '.local/share/orcaslicer-rs/reference'
    with tempfile.TemporaryDirectory(prefix='smooth-') as temp:
        files = sorted(f for top in ('tests/data', 'resources') for f in (reference / top).rglob('*.[sS][tT][lL]')
                       if f.stat().st_size < 600_000)
        for i in range(count):
            files.append(Path(temp, f'{i}.stl'))
            sphere(rng, files[-1])
        same = triangles = open_meshes = closed = 0
        for path in files:
            expected, got = (subprocess.run([program, path], capture_output=True) for program in (oracle, replay))
            if expected.returncode:
                print('the original cannot read', path.name)
                continue
            # The original reads outside its lists for edges that not exactly two triangles share.
            if got.stderr.strip() != b'open edges: 0':
                open_meshes += 1
                continue
            closed += 1
            if expected.stdout == got.stdout:
                same += 1
                triangles += int(expected.stdout.split()[1])
            else:
                print('differs:', path)
        print(f'{same} of {closed} closed meshes identical, {triangles} triangles; {open_meshes} open meshes left out')
        sys.exit(same != closed)


main()
