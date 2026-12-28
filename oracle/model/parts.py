import random
r=random.Random(6621)
for i in range(2000):
    n=i%5+1
    print(n,r.randrange(-1,6),r.randrange(-1,6),*(r.uniform(1,10) if j%6<3 else r.uniform(-100,100) for j in range(n*6)))
