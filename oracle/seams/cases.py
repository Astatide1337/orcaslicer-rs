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

for _ in range(max(1, int(sys.argv[2]) // 5)):
    count = r.randint(6, 48)
    row = [-2, count, r.randint(1, min(6, count-1)), 0, 0]
    for j in range(count):
        row += [r.randint(-300,300)/100, r.randint(-300,300)/100, (j+1)/5, r.randint(1,50)/10]
    print(*row)

# The high bits select the seam mode and the modifier volume.
for j in range(max(1, int(sys.argv[2]) // 5)):
    mode = r.randrange(3) if j % 10 == 0 else r.randrange(3, 5)
    modifier = pick([0, 0, 0, 1, 2, 3, 4, 5, 6])
    flags = r.randrange(64) + 64 * mode + 320 * modifier
    print(-5, r.randint(10, 27), r.randint(10, 27), r.randrange(3), flags)

for _ in range(max(1, int(sys.argv[2]) // 10)):
    print(-4, r.randint(1, 25), r.randint(1, 25), r.randint(1, 100)/10, r.randint(1, 12))

# Exercise the triangular solve across Eigen's eight-row panel boundary.
for _ in range(max(1, int(sys.argv[2]) // 5)):
    count = r.randint(20, 130)
    row = [-2, count, r.randint(1, min(20, count-1)), 0, 0]
    for j in range(count):
        row += [r.randint(-300,300)/100, r.randint(-300,300)/100, (j+1)/5, r.randint(1,50)/10]
    print(*row)

for _ in range(max(1, int(sys.argv[2]) // 10)):
    print(-6, r.randint(10, 27), r.randint(10, 27), r.randrange(3), r.randrange(64))

# Detached zones, full containment and multiple intersections.
for _ in range(max(1, int(sys.argv[2]) // 20)):
    print(-5, r.randint(10, 27), r.randint(10, 27), r.randrange(3), r.randrange(64)+192+320*r.randint(7,24))
