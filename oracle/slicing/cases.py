"""Requests for the slicing oracle: cases.py <seed> <count>"""
import json
import math
import random
import sys

r = random.Random(int(sys.argv[1]))


def pick(*options):
    return r.choice(options)


def floats(options, n=4):
    return ",".join(str(r.choice(options)) for _ in range(n))


def mesh(height):
    """A solid of revolution with a random outline, or a heap of triangles."""
    n = r.randrange(3, 12)
    if r.random() < 0.15:
        v = [[r.uniform(-9, 9), r.uniform(-9, 9), pick(0, height, r.uniform(0, height))] for _ in range(n + 3)]
        return v, [r.sample(range(n + 3), 3) for _ in range(20)]
    rings = r.randrange(2, 9)
    zs = sorted([0, height, *(r.uniform(0, height) for _ in range(rings - 2))])
    v = [[q * math.cos(i * math.tau / n), q * math.sin(i * math.tau / n), z] for z in zs for q in [r.uniform(0.5, 30)] for i in range(n)]
    f = [[k * n + a, k * n + b, k * n + c] for k in range(rings - 1) for i in range(n) for j in [(i + 1) % n] for a, b, c in [(i, j, n + j), (i, n + j, n + i)]]
    f += [[b, b + i + 1, b + i] if b == 0 else [b, b + i, b + i + 1] for b in (0, (rings - 1) * n) for i in range(1, n - 1)]
    return v, f


for _ in range(int(sys.argv[2])):
    height = pick(0.1, 1, 5, 20, 20, r.uniform(0.3, 60))
    layer = pick(0.2, 0.2, 0.1, 0.28, 0.3, round(r.uniform(0.05, 0.6), 2))
    config = {
        "layer_height": str(layer),
        "initial_layer_print_height": str(pick(0.2, 0.2, 0, 0.3, 0.12)),
        "nozzle_diameter": floats([0.4, 0.4, 0.2, 0.6, 0.8]),
        "min_layer_height": floats([0.08, 0, 0.005, 0.07, 0.16]),
        "max_layer_height": floats([0.32, 0, 0.28, 0.03, 0.56]),
        "enable_support": pick("0", "1"),
        "enforce_support_layers": pick("0", "0", "3"),
        "support_filament": str(r.randrange(6)),
        "support_interface_filament": str(r.randrange(6)),
        "raft_layers": pick("0", "0", "0", "1", "2", "3", "6"),
        "raft_contact_distance": str(pick(0, 0.1, 0.2, 0.25)),
        "support_top_z_distance": str(pick(0, 0.1, 0.2, 0.33)),
        "support_bottom_z_distance": str(pick(0, 0.1, 0.2, 0.33)),
        "support_interface_top_layers": str(r.randrange(4)),
        "support_interface_bottom_layers": str(r.randrange(-1, 4)),
        "independent_support_layer_height": pick("0", "1"),
    }
    ranges = []
    if r.random() < 0.5:
        for _ in range(r.randrange(1, 5)):
            lo = pick(0, 0.2, round(r.uniform(0, height), 1), r.uniform(0, height))
            ranges.append([lo, lo + pick(0.1, 2, 2, r.uniform(0, height)), pick(0.1, 0.2, layer, 0.35)])
    v, f = mesh(height)
    matrix = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, height / 2]
    if r.random() < 0.3:
        matrix[0], matrix[5], matrix[10] = pick(1, -1, 0.5), pick(1, 2), pick(1, -1, 1.5)
    if r.random() < 0.2:
        matrix[1], matrix[4], matrix[6] = r.uniform(-1, 1), r.uniform(-1, 1), r.uniform(-1, 1)
    print(json.dumps({
        "config": config, "height": height, "extruders": [r.randrange(5) for _ in range(r.randrange(4))],
        "compensation": pick(1, 1, 1.005, 0.99), "nozzle": r.randrange(1, 5), "ranges": ranges,
        "vertices": v, "faces": f, "matrix": matrix,
        "quality": pick(None, 0, 1, 0.5, r.random()),
        "smooth": pick(None, [5, False], [r.randrange(12), r.random() < 0.5]),
        "edits": [[r.uniform(0, height * 1.05), pick(0.02, 0.05, -0.03, 0.2), pick(0.3, 1, 2.5, 7), r.randrange(4)] for _ in range(r.randrange(4))],
        "precise": r.random() < 0.5, "texture": [pick(8, 32, 64), pick(16, 64, 128), r.random() < 0.5],
    }, separators=(",", ":")))
