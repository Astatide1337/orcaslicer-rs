import os
import random, sys

r = random.Random(int(os.environ.get("ORCA_SEED", 255)))


def emit(p, s):
    print(len(p), len(s), *(x for a in p + s for x in a))


def ring(p):
    return [a + b for a, b in zip(p, p[1:] + p[:1])]


def square(x, y, d):
    return ring([(x, y), (x + d, y), (x + d, y + d), (x, y + d)])


if sys.argv[1] == "bench":
    p = [(r.randrange(300000000), r.randrange(300000000)) for _ in range(50000)]
    for _ in range(5):
        emit(p, [])
    sys.exit()
for i in range(int(sys.argv[1])):
    k = i % 10
    d = r.choice([10, 100, 1000000, 30000000])
    x, y = r.randint(-d, d), r.randint(-d, d)
    n = r.randint(2, 9)
    p, s = [], []
    if k == 0:
        p = [(r.randint(-d, d), r.randint(-d, d)) for _ in range(n * 2)]
    if k == 1:
        s = square(x, y, d)
    if k == 2:
        s = square(x, y, 4 * d) + [
            tuple(b[2:] + b[:2]) for b in reversed(square(x + d, y + d, d))
        ]
    if k == 3:
        s = ring(
            [
                (x, y),
                (x + 1, y),
                (x + d, y),
                (x + 2 * d, y + d),
                (x + d, y + 2 * d),
                (x, y + 2 * d),
            ]
        )
    if k == 4:
        p = [(x + a * d, y + b * d) for a in range(n) for b in range(3)]
    if k == 5:
        s = ring([(x, y - d), (x + d, y), (x, y + d), (x - d, y)])
    if k == 6 or k == 7:
        s = [
            (a * d, r.randint(-d, d), a * d + r.randrange(1, d), r.randint(-d, d))
            for a in range(n)
        ]
        if k == 7:
            p = [(-d, r.randint(-d, d)), (-2 * d, y)]
    if k == 8:
        s = ring(
            [(a * d, r.randrange(d)) for a in range(n)] + [(n * d, 2 * d), (0, 2 * d)]
        )
    if k == 9:
        p = [(x + 2**32, y), (x + d, y), (x, y - d), (x + d, y - d)]
    if i == 10:
        p = []
    if i == 20:
        p = [(0, 1)]
    if i == 30:
        p = [(1, 1)] * 18
    if i == 40:
        p = [(0, 0), (1, 1), (2, 2), (3, 3)]
    if i == 50:
        p = [(-2147483648, 0), (2147483647, 0), (1, 1)]
    # Orca test_voronoi.cpp, "Voronoi missing vertex 1" and "2".
    if i == 61:
        a = 25000000
        s = ring([(a, a), (-a, a), (-a, -a), (-12412500, -a), (a, -a)])
    if i == 62:
        a, b = 50000000, 45000000
        s = ring([(a, a), (-a, a), (-a, -a), (a, -a)]) + ring(
            [(-b, -b), (-b, b), (b, b), (b, 8280000), (b, -b)]
        )
    if i == 63:
        s = [(0, 0, 0, 0)] + s
    emit(p, s)
