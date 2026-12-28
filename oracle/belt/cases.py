import random
import sys

rng = random.Random(int(sys.argv[1]))
identity = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0]
for angle in (0, .0001, -.00011, 45, -45, 90, -90, 180):
    for axis in range(4):
        print(1, 1, axis, angle, 0, 0, 0, 1, 2, -1, -2, 0, 3, 4, 5, *identity,
              1, 1, -1, 2, -5, 0, 0, 0, 1, 2, 3, 1, 0, 1)


def vec(n, a=-25, b=25):
    return [rng.uniform(a, b) for _ in range(n)]


for i in range(int(sys.argv[2])):
    axes = rng.sample(range(3), 3)
    n = rng.randrange(5)
    row = [int(i % 8 != 0), i % 2, rng.randrange(4), *vec(1, -180, 180),
           rng.randrange(2), *vec(1, -95, 95), *(a+3*rng.randrange(3) for a in axes),
           *vec(3, -100, 0), *vec(3, 0, 100), *vec(12, -2, 2), n]
    for j in range(n):
        row.extend([int(j != 1), *vec(12)])
    print(*row)
