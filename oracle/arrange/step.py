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

# Keep the original 2,000 requests unchanged. Extra paths use a separate stream.
print(-2, 85, 6, 0, 0, 0, 0)
print(-1, 120, 2, 20, 0, 0, 0)
for seed in sys.argv[1:]:
    rng = random.Random(int(seed))
    for _ in range(100):
        print(-1, rng.randint(102, 170), rng.randint(2, 6), rng.randint(10, 60), 0, 0, 0)
        print(-2, rng.randint(36, 150), rng.randint(2, 10), 0, 0, 0, 0)
        print(-3, rng.randint(15, 48), rng.randint(2, 5), rng.randint(10, 55),
              rng.randrange(2), rng.randint(1, 90), rng.randint(1, 90))
        print(-4, rng.randint(15, 90), rng.randint(15, 90), rng.randint(8, 100),
              rng.randrange(3), rng.randint(-50, 120), rng.randint(-50, 120))

# FirstFit std::sort partitions equal copies, probes the first item before
# insertion on short runs and compares sequential areas with a 20% threshold.
print(200, 200, 0, 0, 1, 2, 0, 20, 20, 20, 2, 20, 20, 20, 30)
print(250, 250, 1, 0, 3, 3, 0, 20, 20, 10, 1, 26, 20, 10, 1, 32, 20, 10, 1)
print(260, 260, 1, 0, 3, 3, 0, 20, 20, 10, 6, 23, 20, 10, 6, 26, 20, 10, 6)
