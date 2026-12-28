import random
rng = random.Random(255)
for i in range(2400):
    op = i%8
    r,h = rng.uniform(.2,100),rng.uniform(.2,100)
    a,b = rng.uniform(.25,1.3),rng.uniform(.35,1.7)
    if op == 6:
        a = rng.randrange(3,50)
    if op == 7:
        a,b = rng.uniform(.05,.45),rng.uniform(.01,.4)
    print(op,r,h,a,b)
