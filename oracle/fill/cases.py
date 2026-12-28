import random
import sys

rng = random.Random(int(sys.argv[1]))
for i in range(int(sys.argv[2])):
    x, y = (rng.randrange(-150000000, 150000000) for _ in range(2))
    w, h = (rng.randrange(4000000, 22000000) for _ in range(2))
    rings = [[(0, 0), (w, 0), (w, h), (0, h)]]
    if i % 4 == 0:
        rings.append([(w//3, h//3), (w//3, 2*h//3), (2*w//3, 2*h//3), (2*w//3, h//3)])
    elif i % 4 == 1:
        a, b = w//3, h//2
        rings = [[(0, 0), (a, 0), (a, b), (2*a, b), (2*a, 0), (w, 0),
                  (w, h), (2*a, h), (2*a, b+100000), (a, b+100000), (a, h), (0, h)]]
    elif i % 4 == 2:
        rings = [[(0, 0), (w, 0), (w//2, h)]]
    anchor = rng.choice([0., rng.uniform(.1, 4.), 1000.])
    maximum = rng.choice([anchor, max(anchor, rng.uniform(.2, 10.)), 1000.])
    print(int(sys.argv[3]), rng.uniform(-3, 3), rng.randrange(300), rng.uniform(.1, 80), rng.uniform(.31, .85), rng.uniform(0, .15), rng.randrange(250000),
          rng.choice([.45 if sys.argv[3]=="26" else 1, rng.uniform(.01, 1)]), rng.randint(1, 4), rng.randrange(3),
          rng.randrange(2), rng.choice([0., rng.random(), 1.]), rng.uniform(.002, .04), anchor, maximum, len(rings), end='')
    for ring in rings:
        print('', len(ring), *(v for a, b in ring for v in (x+a, y+b)), end='')
    print()
