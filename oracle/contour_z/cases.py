import random,sys
r=random.Random(int(sys.argv[1]))
for i in range(int(sys.argv[2])):
    h=r.randrange(80,350)
    top=[r.randrange(790000,1240000) for _ in range(5)]
    if i%7==0:top=[top[0]]*5
    if i%13==0:top[4]=4000000
    role=r.randrange(5)
    pts=[(r.randrange(-5000000,5000000),r.randrange(-5000000,5000000),r.randrange(-20000,20000)) for _ in range(r.randrange(2,9))]
    if i%4==0:pts.append(pts[0])
    if i%9==0:pts.insert(1,pts[0])
    if i%11==0:pts[0]=(0,0,0)
    if i%21==0:pts=pts[:1]
    if i%29==0:pts=[(-4000000,0,0),(0,0,0),(4000000,0,0)]
    print(h,r.randrange(0,h+1),r.choice([0,1,3,15,45]),role,int(i%19!=0),int(role<2 or i%17==0),len(pts),*top,*(v for p in pts for v in p))
