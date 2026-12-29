"""svg.py CPP SEED COUNT, exact prism model comparison."""
import random
import sys
import tempfile
from pathlib import Path
from compare import dump,rust


def generate(rng,i,paths=False):
    w,h,x,y=(rng.randrange(1,80) for _ in range(4))
    shape=[f'<rect x="{x}" y="{y}" width="{w}" height="{h}"/>',
           f'<circle cx="{x}" cy="{y}" r="{w}"/>',
           f'<ellipse cx="{x}" cy="{y}" rx="{w}" ry="{h}"/>',
           f'<polygon points="{x},{y} {x+w},{y} {x},{y+h}"/>'][i%4]
    if paths:
        shape=[f'<path d="M{x} {y}h{w}v{h}h-{w}z"/>',
               f'<path d="M{x},{y}q{w},-{h} {w*2},0Z"/>',
               f'<path d="M{x},{y}c0,-{h} {w},-{h} {w},0Z"/>'][i%3]
    return f'<svg xmlns="http://www.w3.org/2000/svg" width="200mm" height="200mm" viewBox="0 0 200 200">{shape}</svg>'


if __name__=='__main__':
    cpp,seed,count,*mode=sys.argv[1:]
    rng=random.Random(int(seed))
    ok=0
    with tempfile.TemporaryDirectory() as root:
        for i in range(int(count)):
            path=Path(root)/'shape.svg'
            path.write_text(generate(rng,i,mode==["path"]))
            a,b=(dump(exe,path,'svg') for exe in (cpp,rust))
            if a!=b:
                j=next((k for k,(x,y) in enumerate(zip(a.splitlines(),b.splitlines())) if x!=y),-1)
                print(i,j,a.splitlines()[j][:50],b.splitlines()[j][:50])
            ok+=a==b
    print(f'{ok} of {count} identical')
    sys.exit(ok!=int(count))
