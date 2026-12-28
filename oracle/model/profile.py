import random
r=random.Random(155)
for i in range(1500):
    n=i%17
    print(n,*(v for j in range(n) for v in (r.randint(0,3)/10,r.randint(4,7)/10)),
          *(r.uniform(-10,10) for _ in range(4)),r.uniform(-.0002,.0002),*(r.uniform(-5,5) for _ in range(12)))
