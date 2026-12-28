import math, random, sys
r = random.Random(int(sys.argv[1]))
for i in range(int(sys.argv[2])):
    n=r.choice([3,4,5,8,20,32])
    radius=r.randrange(500000,6000000)
    delta=r.randrange(100000,650000)
    def ring(rad):
        return [(round(rad*math.cos(j*math.tau/n)), round(rad*math.sin(j*math.tau/n))) for j in range(n)]
    hole=r.randrange(2)
    p=ring(radius)
    t=ring(radius+delta*(2*hole-1))
    t.append(t[0])
    ccw=r.randrange(2)
    if not ccw:p.reverse()
    if i%4:p.append(p[0])
    else:p.append((p[0][0],p[0][1]-r.randrange(400000)))
    if i%9==0:p.insert(1,p[0])
    if i%13==0:p.insert(2,p[0])
    if i%37==0:p=[p[0]]*3
    if i%11==0:p=p[:2]
    w=r.choice([p[-1],p[0],(p[-1][0]-30000,p[-1][1]+10000)])
    print(len(p),len(t),ccw,hole,r.randrange(50000,700000),r.randrange(100,8000000),r.randrange(200000,900000),*w,*(v for q in p+t for v in q))
