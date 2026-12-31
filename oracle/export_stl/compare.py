#!/usr/bin/env python3
"""Compare the Rust STL export of parts and negative parts with the original's, byte for byte.

usage: compare.py REFERENCE_BINARY REPLAY_BINARY WORK_DIR
"""
import os
import struct
import subprocess
import sys
from pathlib import Path


def cube(path, side, shells=((0, 0, 0),)):
    s = side / 2
    v = [(x, y, z) for z in (-s, s) for y in (-s, s) for x in (-s, s)]
    faces = [(0, 2, 1), (1, 2, 3), (4, 5, 6), (5, 7, 6), (0, 1, 4), (1, 5, 4),
             (2, 6, 3), (3, 6, 7), (0, 4, 2), (2, 4, 6), (1, 3, 5), (3, 7, 5)]
    out = bytearray(80) + struct.pack("<I", 12 * len(shells))
    for d in shells:
        for f in faces:
            out += struct.pack("<3f", 0, 0, 0)
            for i in f:
                out += struct.pack("<3f", *(a + b for a, b in zip(v[i], d)))
            out += b"\0\0"
    path.write_bytes(out)


def without_a_face(path):
    data = bytearray(path.read_bytes()[:-50])
    data[80:84] = struct.pack("<I", 11)
    return bytes(data)


def part(kind, mesh, offset=(0, 0, 0), rotation=(0, 0, 0), scale=(1, 1, 1)):
    return [kind, str(mesh), *map(str, (*offset, *rotation, *scale))]


def main():
    reference, replay, work = sys.argv[1], sys.argv[2], Path(sys.argv[3])
    work.mkdir(parents=True, exist_ok=True)
    a, b, two = work / "a.stl", work / "b.stl", work / "two.stl"
    cube(a, 20)
    cube(b, 6)
    cube(two, 6, ((-6, 0, 0), (6, 0, 0)))
    (work / "open.stl").write_bytes(without_a_face(b))
    cube(work / "crossing.stl", 6, ((0, 0, 0), (3, 2, 1)))
    big = part("model", a)
    cases = {
        "single": [big],
        "parts": [big, part("model", b, (30, 0, 0), (0.3, 0.2, 0.1), (-1, 1.5, 1))],
        "overlapping parts": [big, part("model", b, (10, 0, 0))],
        "split parts": [part("model", two, rotation=(0, 0, 0.5))],
        "negative away": [big, part("negative", b, (40, 0, 0))],
        "negative inside": [big, part("negative", b)],
        "mirrored negative inside": [big, part("negative", b, scale=(-1, 1, 1))],
        "two negatives": [big, part("negative", b, (-5, 0, 0), scale=(.5, .5, .5)), part("negative", b, (5, 0, 0), scale=(.5, .5, .5))],
        "split negative": [part("model", a, scale=(2, 2, 2)), part("negative", two)],
        "split part and negative": [part("model", two), part("negative", b, (40, 0, 0))],
        "two parts and negative": [big, part("model", b, (30, 0, 0)), part("negative", b)],
        "negative first": [part("negative", b), big],
        "negative crossing": [big, part("negative", b, (10, 0, 0))],
        "open negative": [big, part("negative", work / "open.stl")],
        "crossing negative": [big, part("negative", work / "crossing.stl")],
        "open part": [part("model", work / "open.stl"), part("model", b, (30, 0, 0))],
    }
    for join in (False, True):
        environment = {**os.environ, **({"ORCA_JOIN": "1"} if join else {})}
        print("Mesh boolean" if join else "Export")
        compare(cases, reference, replay, work, environment)


def compare(cases, reference, replay, work, environment):
    for name, parts in cases.items():
        results = []
        for binary, out in ((reference, work / "reference.stl"), (replay, work / "rust.stl")):
            run = subprocess.run([binary, out, *(x for p in parts for x in p)], capture_output=True, text=True, env=environment)
            said = run.stdout.split()
            results.append((said[-1] if said else f"exit {run.returncode}", out.read_bytes()[80:] if run.returncode == 0 else b""))
        (said, want), (got_said, got) = results
        same = "identical" if want == got else f"DIFFERENT ({len(want) // 50} and {len(got) // 50} faces)"
        print(f"{name}: {said}/{got_said} {same}")


if __name__ == "__main__":
    main()
