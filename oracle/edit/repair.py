import random
import sys
rng = random.Random(int(sys.argv[1]))
for i in range(int(sys.argv[2])):
    print(*(rng.uniform(3,50) for _ in range(3)),i%7,rng.randrange(12))
