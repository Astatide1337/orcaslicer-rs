import math
import random
import sys
r=random.Random(int(sys.argv[1]) if len(sys.argv)>1 else 8605)

def ring(n,x,y,radius):
    phase=r.random()
    pts=[]
    for j in range(n):
        a=(j+phase)*math.tau/n
        d=radius*r.uniform(.55,1)
        pts.append((round(x+d*math.cos(a)),round(y+d*math.sin(a))))
    return pts

def run(outer,holes):
    print(r.randrange(2),len(holes),end=" ")
    for pts in [outer,*holes]:
        print(len(pts),*(v for p in pts for v in p),end=" ")
    print()

run([(0,0),(100,0),(100,100),(0,100)],[[(10,10),(10,90),(90,90),(90,10)]])
for i in range(2000):
    n=110 if i%20==19 else r.randrange(6,40)
    outer=ring(n,0,0,10000000)
    holes=[ring(r.randrange(3,16),x,0,1100000)[::-1] for x in [-2000000,2000000][:i%3]]
    run(outer,holes)
run([(0,0),(8000000,5000000),(100000,5000000),(7000000,0)],[])

# Repeated points, edges that touch, overlap or cross, and empty contours.
def degenerate():
    size=r.choice([2,3,4,6,10,30,1000,10**7])
    scale=r.choice([1,1,7,1000,333333])
    def point(): return (r.randint(-size,size)*scale,r.randint(-size,size)*scale)
    def contour():
        kind=r.random()
        if kind<.05: return [point()]*r.randrange(3)
        n=r.choice([3,4,5,8,20,60,99,100,101,130]) if kind<.8 else r.randrange(1,12)
        pts=[point() for _ in range(n)]
        if r.random()<.3:
            c=point(); pts.sort(key=lambda p: math.atan2(p[1]-c[1],p[0]-c[0]))
        for _ in range(r.choice([0,0,1,5])): pts.insert(r.randrange(len(pts)+1),r.choice(pts))
        return pts
    rings=[contour() for _ in range(r.choice([1,1,1,2,2,3,5]))]
    if r.random()<.2: rings.append(r.choice(rings)[::r.choice([1,-1])])
    return rings[0],rings[1:]
for _ in range(int(sys.argv[2]) if len(sys.argv)>2 else 3000): run(*degenerate())
