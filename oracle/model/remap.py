import random
r=random.Random(1387)
for i in range(1600):
    dims=[r.uniform(.04,.3) for _ in range(3)]
    delta=[0,0,0] if i%2==0 else [r.uniform(-.015,.015) for _ in range(3)]
    paint=[r.choice(["-","-","4","8","841","481","0842","84043","4418411"]) for _ in range(12)]
    print(*dims,int(i%3==0),*delta,*paint)
