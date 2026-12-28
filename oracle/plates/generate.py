import math
import random
import sys

r = random.Random(int(sys.argv[1]))
def rect(a,b,c,d):
    return [a,b,c,b,c,d,a,d]

for i in range(int(sys.argv[2])):
    w,h = r.randint(30,350),r.randint(30,350)
    shape = r.choice([rect(0,0,w,h),[0,0,w,0,0,h],[0,0,w,0,w,h,w//2,h//2,0,h],
                      [100+100*f(j*math.pi/16) for j in range(32) for f in (math.cos,math.sin)]])
    m = r.randrange(4)
    areas = [v for _ in range(m) for v in (*rect(r.randrange(20),0,w-r.randrange(10),h),r.choice([20,100,200]))]
    x,y,z = r.uniform(-25,w),r.uniform(-25,h),r.uniform(-30,150)
    angle = r.uniform(-math.pi,math.pi)
    c,s = 25*math.cos(angle),25*math.sin(angle)
    print(len(shape)//2,r.choice([0,100,200]),r.randrange(-1,4),r.randrange(2),r.randrange(2),*shape,m,*areas,
          x,y,z,x+c,y+s,z,x-s,y+c,z,x,y,z+20)
