import math
import random
import sys

rng = random.Random(int(sys.argv[1]))


def rect(x, y, w, h):
    return [(x, y), (x+w, y), (x+w, y+h), (x, y+h)]


def emit(width, height, amount, *polys):
    row = [width, height, amount, len(polys)]
    for poly in polys:
        row.append(len(poly))
        for ring in poly:
            row.append(len(ring))
            for x, y in ring:
                row.extend((round(x*1e6), round(y*1e6)))
    print(*row)


emit(.45, .2, .15, [rect(0, 0, 20, 20)], [rect(0, 0, .8, 4)])
emit(.6, 0, .2, [rect(0, 0, 12, 8), rect(.7, 1, 6, 5)[::-1]])
emit(.8, 0, .25, [[(0, 0), (10, 0), (10, 1), (4, 1), (4, 8), (0, 8)]])
for i in range(int(sys.argv[2])):
    x, y = rng.uniform(-90, 90), rng.uniform(-90, 90)
    w, h = rng.uniform(4, 24), rng.uniform(4, 24)
    poly = [rect(x, y, w, h)]
    if i % 3 == 1:
        a, b = rng.uniform(.1, 1.6), rng.uniform(.1, 1.6)
        poly.append(rect(x+a, y+b, w-2*a, h-2*b)[::-1])
    if i % 3 == 2:
        n = rng.randint(4, 35)
        poly = [[(x+w*r*math.cos(t), y+h*r*math.sin(t))
                 for j in range(n) for t in [math.tau*j/n] for r in [rng.uniform(.15, 1)]]]
    emit(rng.uniform(.3, .95), rng.choice([0, .2]), rng.uniform(.01, .4), poly)
