"""Compare circular edge parameters and double coordinates bit for bit."""
import sys
from pathlib import Path
sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
import limit
import random
import subprocess

cpp,seed,count=sys.argv[1:]
rng=random.Random(int(seed))
cases=[]
for i in range(int(count)):
    r=rng.uniform(0.01,100.)
    a=rng.uniform(-3,3)
    b=a+rng.uniform(0.001,6.28)
    params='0.003 0.5' if i%2 else '0.005 1'
    cases.append(f'0 {r} {a} {b} {params}\n')
def run(exe):
    result=subprocess.run([exe],input=''.join(cases),text=True,capture_output=True,check=True,timeout=90)
    assert len(result.stdout.splitlines())==len(cases)
    return result.stdout.splitlines()
a,b=run(cpp),run('target/release/examples/replay')
same=sum(x==y for x,y in zip(a,b))
print(f'{same} of {count} identical')
sys.exit(same!=len(a))
