import random
import sys

r = random.Random(int(sys.argv[1]))
for _ in range(int(sys.argv[2])):
    n = r.randint(1, 36)
    print(n, r.randrange(n), r.randint(90, 340), r.randint(90, 340),
          r.randint(2, 6), r.randint(-180, 180), r.randint(-150, 400),
          r.randint(-150, 400), r.randint(20, 75), r.randint(10, 80),
          r.randint(-1, 10), r.randint(1, 220))
