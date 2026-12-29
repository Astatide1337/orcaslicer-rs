"""Create cube conflict requests and attach the pinned GLGizmoCut decisions."""
import random
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import limit  # noqa: F401

rng = random.Random(int(sys.argv[2]))
requests = [f'{i%4} {rng.uniform(-11,11)} {rng.uniform(-11,11)} {rng.uniform(.1,4)} {rng.uniform(.1,12)}'
            for i in range(int(sys.argv[3]))]
requests += [f'3 {x} 0 1.25 3' for x in (-1.5,-1.501,-1.499,8.749,8.751)]
def run():
    return subprocess.check_output([sys.argv[1]], input='\n'.join(requests)+'\n', text=True).splitlines()
answers = run()
if answers != run():
    sys.exit('C++ conflict decisions changed')
for q,answer in zip(requests,answers,strict=True):
    if answer not in ('0','1'):
        sys.exit(f'unexpected response {answer}')
    print(q,answer)
