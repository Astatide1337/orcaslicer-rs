import random
import sys

r = random.Random(int(sys.argv[1]))
for _ in range(int(sys.argv[2])):
    x, y = (r.randrange(-100, 100)*1000000 for i in range(2))
    w, h = (r.randrange(2000000, 15000000) for i in range(2))
    tilt = r.choice([0, r.randrange(-900000, 900000)])
    def rect(a,b,c,d,t=0):
        return [4,x+a,y+b,x+c,y+b+t,x+c,y+d+t,x+a,y+d]
    supports = [rect(-2000000,-2000000,r.randrange(w//3),h+2000000),
                rect(w-r.randrange(w//3),-2000000,w+2000000,h+2000000),
                rect(w//3,-2000000,2*w//3,h//4)]
    n = r.choice([0,1,2,2,2,3])
    print(r.randrange(300000,650000),r.choice([0,0,0,0,1.37]),1,*rect(0,0,w,h,tilt),n,
          *(v for p in supports[:n] for v in p))
