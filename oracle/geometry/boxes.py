import math
import random
rng = random.Random(255)
for i in range(3500):
    n = rng.randint(3, 65)
    r = rng.randint(10**6, 500000000)
    a = rng.uniform(-math.pi, math.pi)
    if i % 9 == 0:
        pts = [(0,0),(r,0),(r,r),(0,r)]
    else:
        pts = [(round(r*math.cos(a+j*math.tau/n)), round(r*math.sin(a+j*math.tau/n))) for j in range(n)]
    if i % 2:
        pts.reverse()
    print(len(pts),*(v for p in pts for v in p))

def hull(pts):
    def chain(ordered):
        out = []
        for x, y in ordered:
            while len(out) >= 2:
                (a,b),(c,d) = out[-2:]
                if (c-a)*(y-b) > (d-b)*(x-a):
                    break
                out.pop()
            out.append((x,y))
        return out[:-1]
    pts.sort()
    return chain(pts) + chain(reversed(pts))

for _ in range(2000):
    pts = hull([(rng.randint(-10**8,10**8),rng.randint(-10**7,10**7)) for _ in range(30)])
    print(len(pts),*(v for p in pts for v in p))
