"""Prints seeded clipping requests: cases.py <seed> <count>"""
import math
import random
import sys

rng = random.Random(int(sys.argv[1]))


def ring(cx, cy, r, n, noise=0.0, snap=1):
    phase = rng.random() * math.tau
    pts = []
    for i in range(n):
        a = phase + math.tau * i / n
        d = r * (1 + noise * (rng.random() - 0.5))
        pts.append((round((cx + d * math.cos(a)) / snap) * snap, round((cy + d * math.sin(a)) / snap) * snap))
    return pts


def box(x, y, w, h):
    return [(x, y), (x + w, y), (x + w, y + h), (x, y + h)]


def blob(size):
    """One expolygon, sometimes with the wrong orientation, repeated or degenerate points."""
    cx, cy = (rng.randint(-size, size) for _ in range(2))
    r = rng.randint(size // 20 + 1, size)
    kind = rng.randrange(7)
    snap = max(1, size // 10) if rng.random() < 0.3 else 1
    if kind == 0:
        g = max(1, size // 5)
        contour = box(rng.randint(-5, 5) * g, rng.randint(-5, 5) * g, rng.randint(0, 5) * g, rng.randint(0, 5) * g)
    elif kind == 1:
        contour = ring(cx, cy, r, rng.randint(3, 9), 1.6, snap)
    elif kind == 2:
        contour = ring(cx, cy, r, rng.randint(20, 120), 0.02, snap)
    elif kind == 3:
        contour = [(rng.randint(-size, size), rng.randint(-size, size)) for _ in range(rng.randint(3, 10))]
    elif kind == 4:
        # A comb: many collinear edges and narrow gaps.
        teeth, w, h = rng.randint(2, 8), max(2, r // 10), r
        contour = [(cx, cy)]
        for t in range(teeth):
            x = cx + 2 * t * w
            contour += [(x, cy + h), (x + w, cy + h), (x + w, cy + h // 5), (x + 2 * w, cy + h // 5)]
        contour += [(cx + 2 * teeth * w, cy)]
    else:
        contour = ring(cx, cy, r, rng.randint(4, 40), 0.3, snap)
    holes = []
    for _ in range(rng.choice([0, 0, 1, 1, 2, 3])):
        d = rng.random() * r * 0.5
        a = rng.random() * math.tau
        hole = ring(cx + d * math.cos(a), cy + d * math.sin(a), max(2, r * rng.uniform(0.02, 0.45)), rng.randint(3, 20), 0.2, snap)
        holes.append(hole[::-1])
    out = [contour] + holes
    for path in out:
        if rng.random() < 0.05:
            path.reverse()
        if path and rng.random() < 0.1:
            path.insert(rng.randrange(len(path)), rng.choice(path))
    if rng.random() < 0.02:
        out[0] = out[0][: rng.randrange(3)]
    return out


def shapes(size):
    pick = rng.random()
    if pick < 0.04:
        return []
    if pick < 0.12:
        # Nested rings, islands within holes.
        n, r = rng.randint(2, 5), size
        rings = [box(-r * (n - i) // n, -r * (n - i) // n, 2 * r * (n - i) // n, 2 * r * (n - i) // n) for i in range(n)]
        out = []
        for i in range(0, n, 2):
            out.append([rings[i]] + [r[::-1] for r in rings[i + 1 : i + 2]])
        return out
    return [blob(size) for _ in range(rng.randint(1, 5))]


def pieces(size):
    """Hundreds of small expolygons spread out, for the tiled operations."""
    n = rng.randint(40, 300)
    side = math.ceil(math.sqrt(n))
    step = 2 * size // side + 2
    return [[ring(-size + (i % side) * step, -size + i // side * step, step * 0.4, rng.randint(3, 8), 0.5)] for i in range(n)]


def text(polys):
    out = [len(polys)]
    for poly in polys:
        out.append(len(poly))
        for path in poly:
            out.append(len(path))
            for p in path:
                out += p
    return out


OPERATIONS = [op for op in range(33) if op != 31]
for i in range(int(sys.argv[2])):
    op = OPERATIONS[i % len(OPERATIONS)]
    size = rng.choice([20, 1000, 100_000, 5_000_000, 50_000_000])
    d = size * rng.choice([0.001, 0.01, 0.05, 0.3])
    d1, d2 = (round(rng.uniform(-d, d), 2) for _ in range(2))
    join = rng.choice([0, 1, 2, 2])
    limit = rng.choice([0, 1.2, 2, 3, 5, d * 0.1])
    a = pieces(size) if op == 19 and rng.random() < 0.3 else shapes(size)
    print(op, d1, d2, join, limit, rng.randrange(5), *text(a), *text(shapes(size)))
