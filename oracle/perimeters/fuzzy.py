import random
import sys

r = random.Random(int(sys.argv[1]))
for i in range(int(sys.argv[2])):
    x,y = r.randrange(-10000000,10000000),r.randrange(-8000000,8000000)
    w,h = r.randrange(100000,8000000),r.randrange(100000,8000000)
    print(i%6,r.randrange(3),r.randrange(6),r.randrange(2),r.randrange(30),
          r.randrange(100000,1200000),r.randrange(10000,600000),
          r.uniform(.1,4),r.randrange(1,9),r.uniform(.1,.9),4,
          x,y,x+w,y+14245,x+w+24254,y+h,x,y+h)
