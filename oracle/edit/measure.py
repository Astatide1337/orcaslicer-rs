"""Pairs of world-space features in both selection orders."""
import random, sys

rng = random.Random(int(sys.argv[1]))
def point():
    return [rng.randrange(-256, 257) / 8 for _ in range(3)]
def axis():
    if rng.randrange(2):
        v = point()
        return [x / sum(y*y for y in v)**0.5 for x in v]
    a = [0]*3
    a[rng.randrange(3)] = rng.choice([-1, 1])
    return a
for i in range(int(sys.argv[2])):
    x, y = [1, 2, 4, 8][i % 4], [1, 2, 4, 8][(i // 4) % 4]
    n = axis()
    def feature(t):
        a, b = point(), point()
        if t == 8:
            a = axis()
        if t == 4:
            b = n
        return [t,*a,*b,rng.randrange(1, 40)]
    print(rng.randrange(2), *feature(x), *feature(y))
# Additional independently oriented circles, retaining the original feature corpus.
for _ in range(int(sys.argv[2])):
    n = axis()
    a = feature(4)
    n = axis()
    print(0, *a, *feature(4))
