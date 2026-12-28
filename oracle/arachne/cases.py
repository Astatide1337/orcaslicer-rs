"""Deterministic scaled contours for the medial axis oracle."""
import os
import math
import random
import sys

rng = random.Random(int(os.environ.get("ORCA_SEED", 7545)))
rand = rng.randint


def box(x, y, w, h):
    return [(x, y), (x+w, y), (x+w, y+h), (x, y+h)]


def shape(kind):
    w, h = rand(5_000_000, 40_000_000), rand(5_000_000, 30_000_000)
    t = rand(100, 2_000_000)
    if kind < 2:
        n = rand(4, 32)
        ring = []
        for i in range(n):
            a = i * math.tau / n
            r = w if not kind or i % 2 else rand(10000, w)
            ring.append((round(r*math.cos(a)), round(r*math.sin(a))))
        return [ring]
    if kind == 2:
        ring = [(0, 0), (w, 0)]
        for i in range(9, 0, -2):
            ring.extend([(x*w//9, y) for x, y in [(i, h), (i-1, h), (i-1, t)]])
            if i > 1:
                ring.append(((i-2)*w//9, t))
        return [ring]
    if kind == 3:
        return [[(0, 0), (w, 0), (w, t), (0, rand(1, 900000))]]
    if kind in (4, 5):
        holes = [box(t, t, w//3, h//3)[::-1]]
        if kind == 5:
            holes.append(box(t+w//3, t+h//3, 100000, 100000)[::-1])
        return [box(0, 0, w, h), *holes]
    if kind == 6:
        return [[(0,0),(t,0),(t,h//2),(w,h//2),(w,h//2+t),(t,h//2+t),(t,h),(0,h)]]
    if kind == 7:
        return [[(0,0),(w,0),(w,h),(w//2,h),(w//2-2,h-1),(0,h)]]
    if kind == 8:
        return [[(0,0),(w,0),(w,0),(w,t),(0,t)]]
    return [box(0, 0, w, t)]


for i in range(int(sys.argv[1])):
    dx, dy = rand(-100000000, 100000000), rand(-100000000, 100000000)
    rings = shape(i % 10)
    row = [rng.choice([0, 100, 200000, 450000]), rng.choice([900000, 3000000, 100000000]), len(rings)]
    for ring in rings:
        row.append(len(ring))
        for x, y in ring:
            row.extend([x+dx, y+dy])
    print(*row)

# Empty rings, collapsed edges, collinear and sub-resolution triangles.
for ring in [[], [(0, 0)], [(0, 0), (90000, 0)], [(0, 0), (90000, 0), (180000, 0)],
             [(0, 0)] * 3, [(0, 0), (10, 0), (0, 1)]]:
    print(0, 5000000, 1, len(ring), *(a for p in ring for a in p))
print(0, 5000000, 0)
