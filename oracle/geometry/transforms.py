import random
r = random.Random(23072)
for i in range(3000):
    m = [r.uniform(-3, 3) for _ in range(12)]
    if i % 5 == 0:
        m = [r.choice([-1, 1]) if j in (0,5,10) else 0 for j in range(12)]
    print(i % 3, *m, *(r.uniform(-15, 15) for _ in range(3)))
for i in range(1200):
    m=[0]*12
    scale=r.uniform(.1,5.)
    for j in range(3):
        m[4*j+(i+j)%3]=r.choice([-1,1])*(scale if i%4==0 else r.uniform(.1,5.))
    print(i%3,*m,*(r.uniform(-15,15) for _ in range(3)))
