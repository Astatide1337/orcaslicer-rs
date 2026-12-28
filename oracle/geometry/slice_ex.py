"""Extend mesh oracle inputs with closing, offset and resolution in mm."""
import random
import sys

if sys.argv[1:] == ["--benchmark"]:
    # Tile the largest OBJ nine times, then slice 64 evenly spaced planes.
    row = max(sys.stdin, key=lambda r: int(r.split(" ", 2)[1])).split()
    n, m = map(int, row[:2])
    vertices = list(map(float, row[4:4+3*n]))
    faces = list(map(int, row[4+3*n:4+3*(n+m)]))
    lo, hi = min(vertices[2::3]), max(vertices[2::3])
    points = [q + (50*(j%3), 50*(j//3), 0)[i%3]
              for j in range(9) for i, q in enumerate(vertices)]
    indices = [q+n*j for j in range(9) for q in faces]
    zs = [lo+(hi-lo)*(j+.5)/64 for j in range(64)]
    for _ in range(6):
        print(n*9, m*9, 64, 0, *points, *indices, *zs, .049, 0, .0125)
    sys.exit()

rng = random.Random(255)
settings = [(0, 0, 0), (.049, 0, .0125), (0, -.07, 0), (.01, .08, .001), (.08, -.03, .02)]
for i in range(2000):
    vertices, faces = [], []
    for j in range(1 + i % 4):
        vertices.extend(rng.uniform(-20, 20) for _ in range(12))
        faces.extend(4*j + x for x in (0,2,1,0,1,3,0,3,2,3,1,2))
    print(len(vertices)//3, len(faces)//3, 5, i%8, *vertices, *faces,
          -10, -5, 0, 5, 10, *rng.choice(settings))
for i, row in enumerate(sys.stdin):
    print(row.strip(), *settings[i % len(settings)])
