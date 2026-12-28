import random
rng = random.Random(255)
for i in range(2000):
    if i%2:
        v=[rng.uniform(-20,20) for _ in range(12)]
        f=[0,2,1,0,1,3,0,3,2,3,1,2]
    else:
        x,y,z=[rng.uniform(1,100) for _ in range(3)]
        v=[x,y,0,x,0,0,0,0,0,0,y,0,x,y,z,0,y,z,0,0,z,x,0,z]
        f=[0,1,2,0,2,3,4,5,6,4,6,7,0,4,7,0,7,1,1,7,6,1,6,2,2,6,5,2,5,3,4,0,3,4,3,5]
    zs=sorted(set(v[2::3]))
    zs=sorted(zs+[rng.uniform(zs[0],zs[-1]) for _ in range(4)])
    print(len(v)//3,len(f)//3,len(zs),0,*v,*f,*zs)
