"""op count large_printer has_start sx sy followed by count (ax ay bx by reversible)."""
import os
import random
import sys

r = random.Random(int(os.environ.get("ORCA_SEED", 255)))
def case(t, op, n):
    step = r.choice([1, 50, 10000, 1000000])
    def point(i):
        if t == 0:
            return i % 10 * step, i // 10 * step
        if t == 1:
            return r.randrange(4)*step, r.randrange(4)*step
        if t == 2:
            return i*step, 0
        if t == 3:
            return tuple(r.randint(-900000000,900000000) for _ in range(2))
        return tuple(r.randrange(3)*1000000+r.randint(-500,500) for _ in range(2))
    args = [op,n,r.randrange(2),r.randrange(2),*point(r.randrange(n+1))]
    for i in range(n):
        a = point(i)
        b = (i*step,10000) if t == 2 else a if r.randrange(4)==0 else point(i+1)
        args.extend((*a,*b,r.randrange(2)))
    print(*args)

if len(sys.argv)>1:
    for _ in range(5):
        case(3,sys.argv[1],3000)
else:
    for i in range(21600):
        op = 'grfclpsbt'[i%9]
        limit = 20 if op=='p' else 60
        n = r.randrange(limit) if i>=90 else i//9
        if i%97==0:
            n = r.randrange(100,351) if op!='p' else 40
        case(r.randrange(5),op,n)
    for i in range(400):
        case(i%5,'eo'[i%2],r.randrange(80))
    for op in 'tsb':
        case(0,op,512)
