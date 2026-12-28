import random
rng = random.Random(246)
for i in range(2500):
    n = rng.randint(3, 125)
    points = [(rng.uniform(-250, 250), 0 if i % 8 == 0 else rng.uniform(-250, 250)) for _ in range(n)]
    print(n, rng.choice([1, 5, 20, 30]), *(x for p in points for x in p))
