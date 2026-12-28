import math
import random
rng = random.Random(255)
for i in range(4000):
    r = rng.uniform(1e5, 1e8)
    a = rng.uniform(-math.pi, math.pi)
    step = rng.uniform(-.35, .35)
    n = rng.randint(2, 55)
    tol = rng.choice([0, 100, 200, 5000, 50000, 500000])
    points = []
    for j in range(n):
        if i % 3 == 0 and j == n // 2:
            step *= -1
        a += step
        points.extend([round(r*math.cos(a)), round(r*math.sin(a))])
    print(n, tol, *points)
