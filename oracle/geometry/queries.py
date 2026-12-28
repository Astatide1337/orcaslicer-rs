import math
import random
r=random.Random(92491)
for i in range(3000):
    n=3+i%30
    v=[tuple(r.uniform(-10,10) for _ in range(3)) for _ in range(n)]
    f=[r.sample(range(n),3) for _ in range(n-2)]
    p=[r.uniform(-8,8) for _ in range(3)]
    d=[-x/math.hypot(*p) for x in p]
    if i%3==0:
        d=[0,0,1]
    if i%5==0:
        v=[(x,y,z) for x in (-1,1) for y in (-1,1) for z in (-1,1)]
        f=[]
        for a,b,c,e in [(0,1,3,2),(4,6,7,5),(0,4,5,1),(2,3,7,6),(0,2,6,4),(1,5,7,3)]:
            f.extend([(a,b,c),(c,e,a)])
        p=[0,0,-5]
        d=[0,0,1]
        r.shuffle(f)
    print(len(v),len(f),i%2,*(x for point in v+f for x in point),*p,*d)
