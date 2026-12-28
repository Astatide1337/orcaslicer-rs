import random
import sys

r = random.Random(int(sys.argv[1]))
pick = r.choice
for _ in range(int(sys.argv[2])):
    mode = r.randrange(5)
    direction = pick([-1, 1])
    w, h = (r.randint(1, 200) / 10 for _ in range(2))
    shape = [(0, 0), (w, 0), (w, h)]
    if r.getrandbits(1):
        shape += [(w/2, h), (w/2, h/2), (0, h/2)]
    else:
        shape.append((0, h))
    v = r.randrange(len(shape))
    row = [mode, v, direction, pick([-1, 0.1, 2]), r.randrange(4)]
    hole = r.randrange(2)
    for layer in range(2):
        count = r.randint(1, 4)
        row.append(count)
        for j in range(count):
            source = layer == (direction < 0) and j == 0
            dx, dy = (0, 0) if source else [pick([0, 0.01, r.randint(-20, 20)/10]) for _ in range(2)]
            row += [hole if not j else 1-hole, int(r.random() > 0.04),
                    pick([0.2, 0.4, 0.6]), 0.4, len(shape)]
            for x, y in shape:
                row += [round(x+dx, 5), round(y+dy, 5)]
                if source:
                    paint = pick([0, 1, 1, 1, 2])
                    row += [r.randint(-314, 314)/100, r.randrange(100)/100,
                            pick([0, 0, 0.03, 0.7]), pick([-1, -0.5, 0, 0]),
                            paint, int(paint == 2 and r.getrandbits(1))]
    print(*row)

for _ in range(max(1, int(sys.argv[2]) // 20)):
    print(-1, r.randint(10, 27), r.randint(10, 27), r.randrange(3), r.randrange(64))
