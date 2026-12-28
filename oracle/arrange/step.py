import random
import sys

for seed in sys.argv[1:]:
    rng = random.Random(int(seed))
    for _ in range(1000):
        w, h = rng.randint(140, 260), rng.randint(150, 260)
        tools = rng.randint(1, 4)
        n = rng.randint(max(2, tools), 5)
        print(w, h, int(rng.random() < .25), rng.choice([0, 0, rng.randint(20, 75)]),
              tools, n, int(rng.random() < .15), end='')
        for j in range(n):
            x = w + 10 if j == 0 and rng.random() < .08 else rng.randint(10, 55)
            print('', x, rng.randint(10, 55), rng.randint(5, 95), rng.choice([1, 1, 1, 2]), end='')
        print()
