"""compare.py CPP SEED COUNT. Compare triangle IDs, order and orientations."""
import sys
from pathlib import Path
sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
import limit
import math
import random
import subprocess


def polygon(rng,i):
    x,y=rng.uniform(-10,10),rng.uniform(-10,10)
    a,b=rng.uniform(1,100),rng.uniform(1,100)
    if i%3==0:
        return [(x,y),(x+a,y),(x+a,y+b),(x,y+b)]
    n=rng.randrange(3,50)
    shift=rng.random()
    return [(x+a*math.cos(t),y+b*math.sin(t)) for t in (shift+j*math.tau/n for j in range(n))]


if __name__=='__main__':
    cpp,seed,count=sys.argv[1:]
    rng=random.Random(int(seed))
    cases=[polygon(rng,i) for i in range(int(count))]
    data=''.join(f'{len(p)} '+ ' '.join(f'{x} {y}' for x,y in p)+'\n' for p in cases)
    def run(exe):
        lines=subprocess.run([exe],input=data,text=True,capture_output=True,check=True,timeout=60).stdout.splitlines()
        assert len(lines)==len(cases)
        return lines
    a,b=run(cpp),run('target/release/examples/replay')
    for k in range(3):
        misses=[i for i in range(k,len(a),3) if a[i]!=b[i]]
        print(k,len(misses),'different',len([i for i in misses if b[i]=='error']),'rejected')
        if misses:
            i=misses[0]
            print(i,a[i][:120],b[i][:120])
    same=sum(x==y for x,y in zip(a,b))
    print(f'{same} of {count} identical')
    sys.exit(same!=len(a))
