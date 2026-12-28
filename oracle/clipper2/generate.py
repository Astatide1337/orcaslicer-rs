"""Records are op, two enum indices, flags, delta, and three counted path sets."""
import os
import math
import random
import sys

rng = random.Random(int(os.environ.get("ORCA_SEED", 255)))
rand = rng.randrange


def polygon(n, scale=1, base=0):
    pts = []
    for i in range(n):
        x, y = rand(-8, 9), rand(-8, 9)
        if i and rand(5) == 0:
            x = pts[-1][0]
            if rand(2):
                y = pts[-1][1]
        pts.append((x, y))
    return [(base + x * scale, base + y * scale) for x, y in pts]


def box(x, y, size):
    return [(x, y), (x + size, y), (x + size, y + size), (x, y + size)]


def pack(paths):
    yield len(paths)
    for p in paths:
        yield len(p)
        for x, y in p:
            yield x
            yield y


for i in range(int(sys.argv[1])):
    op = [0, 1, 2, 3, 4, 5, 6, 7, 8, 0, 1, 2][i % 12]
    if len(sys.argv) > 2:
        op = 9
    a, b, f, d = rand(1, 5), rand(4), rand(4), rand(1, 5)
    scale = rng.choice([1, 1, 1, 10, 1000000]) if op in (0, 1, 8, 9) else 1
    base = 10**12 if scale > 1 and rand(2) else 0
    s = [polygon(rand(1, 14), scale, base) for _ in range(rand(1, 4))]
    c, o = [], []
    if op in (0, 1, 8, 9):
        c = [polygon(rand(3, 12), scale, base)]
        if op != 8 and rand(2):
            o = [polygon(rand(2, 9), scale, base)]
    elif op == 2:
        a, b, f, d = rand(4), rand(5), rand(16), rng.choice([-3, -1, 1, 2, 5])
        if rand(4) == 0:
            s = [box(0, 0, 20000000), box(5000000, 5000000, 10000000)[::-1]]
            d *= 1000000
            f &= ~4
    elif op == 5:
        size = rand(20, 1000)
        s = [box(0, 0, size)]
        if rand(2):
            s.append(box(2, 2, size // 2)[::-1])
        else:
            s[0].insert(2, (size * 2, size // 2))
    elif op == 6:
        a = rand(2)
        s = [polygon(rand(2, 7))]
        c = [box(0, 0, rand(1, 4))]
    print(op, a, b, f, d, *pack(s), *pack(c), *pack(o))

if len(sys.argv) == 2:
    # Exercise unstable sorting with distinct identities on equal keys.
    for n in range(1, 257):
        print(11, 0, 0, 0, 0, *pack([[(rand(5), i) for i in range(n)]]), 0, 0)
    for _ in range(1000):
        print(10, 0, 0, 0, 0, *pack([polygon(9, 1, 2**54), polygon(12, 10**9)]), 0, 0)
    rng.seed(int(os.environ.get("ORCA_SEED", 17)))
    for i in range(4000):
        n = rand(3, 70)
        v = []
        for j in range(n):
            r = rand(1000, 5000)
            angle = j * math.tau / n
            v.append((round(r * math.cos(angle)), round(r * math.sin(angle))))
        if i % 4 >= 2:
            v.reverse()
        print(5, 0, 0, i % 2, 0, *pack([v]), 0, 0)

for i in range(1000):
    op = 12 if len(sys.argv) == 2 else 13
    print(op, rand(4), rand(5), rand(4), rng.choice([-3, 2, 4]),
          *pack([polygon(rand(3, 10))]), *pack([box(0, 0, 2)]), 0)
