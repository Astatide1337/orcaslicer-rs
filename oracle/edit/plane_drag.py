import random
import sys

rng = random.Random(int(sys.argv[1]))
for i in range(int(sys.argv[2])):
    print(i % 2, *(rng.uniform(-100, 100) for _ in range(12)))
