import math
import random
r=random.Random(8605)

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
