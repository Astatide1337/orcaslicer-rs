import math
import random
r=random.Random(255)
for i in range(3000):
    n=3+i%40
    phase=r.random()
    pts=[]
    for j in range(n):
        a=(j+phase)*math.tau/n
        d=10000000*(1 if i<1000 else r.uniform(.6,1))
        pts.append((round(d*math.cos(a)),round(d*math.sin(a))))
    print(0,n,*(v for p in pts for v in p))
for i in range(1000):
    n=3+i%32
    print(1,4,-20000000,-20000000,20000000,-20000000,20000000,20000000,-20000000,20000000,n,end=' ')
    for j in range(n):
        a=-j*math.tau/n
        d=r.randint(3000000,12000000)
        print(round(d*math.cos(a)),round(d*math.sin(a)),end=' ')
    print()
for i in range(2,43):
    print(0,i+3,*(v for x in range(i+1) for v in (x,0)),i,5,0,5)
