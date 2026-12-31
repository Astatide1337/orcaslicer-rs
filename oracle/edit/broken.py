"""Differential repair of indexed soups. Run via oracle/edit/run.sh --broken."""
import math
import os
from pathlib import Path
import random
import subprocess
import sys


def obj(name):
    root = Path(os.environ.get("ORCA_REFERENCE", "~/.local/share/orcaslicer-rs/reference")).expanduser()
    points, faces = [], []
    for line in (root / "tests/data" / name).read_text().splitlines():
        fields = line.split()
        if fields[:1] == ["v"]:
            points.append(tuple(map(float, fields[1:4])))
        if fields[:1] == ["f"]:
            ids = [int(x.split("/")[0]) - 1 for x in fields[1:]]
            faces.extend((ids[0], a, b) for a, b in zip(ids[1:], ids[2:]))
    return points, faces


def tube(n, radii, height):
    return open_cap([(n, r, 0, 0) for r in radii], height)


def open_cap(rims, height):
    points, faces = [], []
    for j, (n, r, x, y) in enumerate(rims):
        offset = len(points)
        for i in range(n):
            angle = math.tau * i / n
            points.extend((x + r * math.cos(angle), y + r * math.sin(angle), z) for z in (0, height))
            a, b = offset + 2 * i, offset + 2 * ((i + 1) % n)
            for t in [(a, b, b + 1), (a, b + 1, a + 1)]:
                faces.append(t[::-1] if j else t)
    return points, faces


def perforated_cap(rng):
    rims = [(rng.randint(24, 64), 10, 0, 0)]
    holes = rng.randint(2, 4)
    phase = rng.uniform(0, math.tau)
    for i in range(holes):
        angle = phase + math.tau * i / holes
        rims.append((rng.randint(8, 24), rng.uniform(1, 2.5), 5 * math.cos(angle), 5 * math.sin(angle)))
    return open_cap(rims, rng.uniform(5, 20))


def folded_cap(tip):
    # Keep the crossing below the five-percent threshold for local repair.
    points = []
    faces = [(0, 2, 1), (0, 3, 2)]
    for z in range(21):
        points.extend((x, y, z) for x, y in [(0, 0), (10, 0), (10, 10), (0, 10)])
        if z < 20:
            for i in range(4):
                a, b = 4 * z + i, 4 * z + (i + 1) % 4
                faces.extend([(a, b, b + 4), (a, b + 4, a + 4)])
    points.append(tip)
    faces.extend((80 + i, 80 + (i + 1) % 4, 84) for i in range(4))
    return points, faces


def cases(rng):
    cube, triangles = obj("20mm_cube.obj")
    for family, shift in [("shells", (9, 8, 6)), ("edge", (20, 20, 0)), ("vertex", (20, 20, 20))]:
        points, faces = cube.copy(), triangles.copy()
        for i in range(rng.randint(2, 4)):
            ids = []
            for p in cube:
                q = tuple(x + (i + 1) * d for x, d in zip(p, shift))
                if q not in points:
                    points.append(q)
                ids.append(points.index(q))
            reverse = rng.choice([True, False])
            faces.extend(tuple(ids[k] for k in (t[::-1] if reverse else t)) for t in triangles)
        yield family, points, faces
    yield "long", *tube(rng.randint(101, 140), [rng.uniform(7, 14)], rng.uniform(5, 20))
    yield "nested", *tube(rng.randint(5, 64), [10, rng.uniform(3, 8)], rng.uniform(5, 20))
    points = cube.copy()
    points[rng.randrange(4, 8)] = (rng.uniform(3, 17), rng.uniform(3, 17), rng.uniform(-10, -1))
    yield "intersection", points, triangles
    x, y, z = next(p for p in points if p[2] < 0)
    yield "local", *folded_cap((10 + x / 100, y / 2, 20 + z / 10000))
    for family in ["duplicate", "degenerate", "orientation", "mixed"]:
        names = ["20mm_cube.obj", "pyramid.obj", "2x20x10.obj", "bridge.obj", "cube_with_hole.obj"]
        points, faces = obj(rng.choice(names))
        if family in ("orientation", "mixed"):
            for i in rng.sample(range(len(faces)), rng.randint(1, len(faces))):
                faces[i] = faces[i][::-1]
        if family in ("duplicate", "mixed"):
            faces.extend(rng.choices(faces, k=rng.randint(1, 5)))
        if family in ("degenerate", "mixed"):
            a, b, _ = rng.choice(faces)
            if rng.randrange(2):
                points.append(tuple((x + y) / 2 for x, y in zip(points[a], points[b])))
                faces.append((a, b, len(points) - 1))
            else:
                faces.append((a, b, b))
        if family == "mixed":
            faces.pop(rng.randrange(len(faces)))
        yield family, points, faces


def encode(points, faces):
    return " ".join(map(str, [len(points), len(faces)] + [v for row in points + faces for v in row]))


def run(binary, rows):
    output = subprocess.check_output([binary, "--mesh"], text=True, input="\n".join(rows) + "\n")
    lines = output.splitlines()
    if len(lines) != len(rows):
        raise ValueError(f"{binary} returned {len(lines)} results for {len(rows)} meshes")
    return lines


def main(cpp, rust, seed, count):
    rng = random.Random(int(seed))
    caps_rng = random.Random(f"perforated:{seed}")
    samples = {}
    for _ in range(int(count)):
        for family, points, faces in cases(rng):
            samples.setdefault(family, []).append(encode(points, faces))
        samples.setdefault("perforated", []).append(encode(*perforated_cap(caps_rng)))
    failed = False
    for family, rows in samples.items():
        first, second, got = (run(binary, rows) for binary in (cpp, cpp, rust))
        varied = [i for i, (a, b) in enumerate(zip(first, second)) if a != b]
        diff = [i for i, (a, b, c) in enumerate(zip(first, second, got)) if a != b or a != c]
        print(f"{family}: {len(rows) - len(diff)}/{len(rows)}, C++ varies {varied}, mismatch {diff}", flush=True)
        if diff:
            failed = True
            i = diff[0]
            print("  first header", first[i].split()[:10], got[i].split()[:10])
    return int(failed)


if __name__ == "__main__":
    sys.exit(main(*sys.argv[1:]))
