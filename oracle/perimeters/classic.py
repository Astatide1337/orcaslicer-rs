import random
import sys
r = random.Random(int(sys.argv[1]))
for i in range(int(sys.argv[2])):
    x,y = r.randrange(-80000000,80000000),r.randrange(-80000000,80000000)
    w,h = r.randrange(200000,20000000),r.randrange(200000,18000000)
    shape = [4,x,y,x+w,y,x+w,y+h,x,y+h]
    hole = i%4==1
    if hole:
        a,b=x+w//4,y+h//4
        c,d=x+3*w//4,y+3*h//4
        shape.extend([4,a,b,a,d,c,d,c,b])
    if i%4==2:
        shape=[6,x,y,x+w,y,x+w,y+h//3,x+w//2,y+h//3,x+w//2,y+h,x,y+h]
    if i%4==3:
        shape[4]+=h//4
    extra = []
    if len(sys.argv) > 3:
        extra = [r.randrange(2), r.randrange(3), r.randrange(2), r.choice([0, 4]), r.randrange(2), r.choice([0, 15, 100]), r.choice([0, 0, 45, 120]), r.randrange(2), r.choice([0, 3]), r.choice([0, 3])]
    print(r.randrange(4),r.randrange(6),r.randrange(3),r.randrange(2),r.randrange(2),
          r.randrange(2),r.randrange(2),r.choice([0,0,0,1,2]),r.choice([.42,.45,.5]),r.choice([.4,.46,.53]),-(1+hole) if extra else 1+hole,*extra,*shape,r.randrange(2),r.randrange(2),r.randrange(2),r.randrange(2),
          r.randrange(2),r.randrange(-w,w),r.randrange(-h,h),r.choice([0,1,2]) if hole else 0,r.randrange(2),r.randrange(2))
