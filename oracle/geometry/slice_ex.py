"""Extend mesh oracle inputs with closing, offset and resolution in mm."""
import random
import sys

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
