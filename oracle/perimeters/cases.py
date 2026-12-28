import random
import sys

r = random.Random(int(sys.argv[1]))
for _ in range(int(sys.argv[2])):
    n = r.randrange(32)
    values = [r.randrange(8), r.choice([0, 1, 5]), r.choice([0, 400000, 450000, 900000]), n]
    for i in range(n):
        size = r.choice([0, 2, 2, 3, 4])
        values.append(size)
        values.extend(r.randrange(8) * 400000 for _ in range(2 * size))
    print(*values)
