import math, random, sys
r=random.Random(int(sys.argv[1]))
for i in range(int(sys.argv[2])):
    n=r.choice([3,4,6,12,24,32])
    radius=r.randrange(600000,18000000)
    count=r.randrange(2,6)
    data=[count,r.randrange(80,301)]
    for layer in range(count):
        radius+=r.choice([0,r.randrange(-100000,520000)])
        p=[(round(radius*math.cos(j*math.tau/n)),round(radius*math.sin(j*math.tau/n))) for j in range(n)]
        if i%3:p.append(p[0])
        if i%11==0:p.insert(1,p[0])
        if i%17==0:p.reverse()
        if i%73==0:p=[p[0]]*4
        if i%5==0:p[1]=(p[1][0]+r.randrange(500000),p[1][1])
        data.extend([len(p),*(v for q in p for v in q)])
    print(*data)
