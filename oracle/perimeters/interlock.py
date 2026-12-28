import random
import sys

rng = random.Random(int(sys.argv[1]))
for case in range(int(sys.argv[2])):
    n = rng.randrange(2, 13)
    r = 3 if case % 7 == 0 else 2
    args = [n, r, rng.choice([0, 30, 45, 90, 117]), rng.choice([0.4, 0.6, 0.8, 1.]), rng.randint(1, 3), rng.randint(1, 3), rng.choice([0, 0, 1, 2])]
    for i in range(r):
        args.extend([i if case % 13 else 0, rng.choice([400000, 450000, 500000])])
    x = rng.randint(-4, 70) * 1000000
    y = rng.randint(-4, 70) * 1000000
    h = rng.randint(3, 10) * 1000000
    widths = [rng.randint(1, 15) * 500000 for _ in range(r)]
    for z in range(n):
        left = x
        for i, width in enumerate(widths):
            right = x + sum(widths[:i+1]) + (z // 3 * 100000 if i == 0 else 0)
            if case % 5 == 0 and z == n-1 and i == 0:
                args.append(0)
            else:
                args.extend([4, left, y, right, y, right, y+h, left, y+h])
            left = right
    print(*args)
