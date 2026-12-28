"""Printer-sized contours with holes, noise and shared edges. usage: contours.py SEED COUNT"""
import random,math,sys
r=random.Random(int(sys.argv[1])); N=int(sys.argv[2])
def blob(cx,cy,R,n,j):
    p=[]
    for i in range(n):
        a=2*math.pi*i/n; q=R*(1+r.uniform(-j,j)); p.append((round(cx+q*math.cos(a)),round(cy+q*math.sin(a))))
    return p
def grid(R):
    c=r.randrange(1,40)*10**4; return [(r.randrange(-R,R)*c,r.randrange(-R,R)*c) for _ in range(r.randrange(3,60))]
def pack(ps): return ' '.join([str(len(ps))]+[' '.join([str(len(p))]+[f'{x} {y}' for x,y in p]) for p in ps])
def shape():
    k=r.randrange(4); R=r.choice([3*10**5,5*10**6,4*10**7]); cx,cy=r.randrange(-R,R),r.randrange(-R,R)
    if k==0: return [blob(cx,cy,R,r.randrange(3,400),r.choice([0,1e-6,.01,.3])),blob(cx,cy,R//2,r.randrange(3,200),.05)[::-1]]
    if k==1: return [grid(r.randrange(2,30))]
    if k==2: return [[(x*R//5,y*R//5),((x+1)*R//5,y*R//5),((x+1)*R//5,(y+1)*R//5),(x*R//5,(y+1)*R//5)] for x in range(r.randrange(1,6)) for y in range(r.randrange(1,6)) if r.random()<.7] or [grid(4)]
    return [blob(r.randrange(-R,R),r.randrange(-R,R),R//3,r.randrange(3,50),.1) for _ in range(r.randrange(1,9))]
for i in range(N):
    op=r.choice([0,1,1,1,2,2,3,4,7,8,5])
    a,b,f,d=r.randrange(1,5),r.randrange(4),r.randrange(4),r.randrange(1,5)
    if op==2: a,b,f,d=r.randrange(4),r.randrange(5),r.randrange(16)&~4,r.choice([-1,1])*r.choice([50,10000,225000,450000,10**6])
    if op==7: d=r.choice([5,12500,100000])
    s=shape(); c=shape() if op in(0,1,8) else []; o=[grid(9)] if op in(0,1) and r.random()<.3 else []
    if op==5: s=[blob(0,0,10**5,r.randrange(3,90),r.choice([0,.2]))]
    print(op,a,b,f,d,pack(s),pack(c),pack(o))
