import random
r = random.Random(8201)
for i in range(3000):
    n = 4 + i % 32
    print(n, *(r.uniform(-100,100) for _ in range(n*3)))
