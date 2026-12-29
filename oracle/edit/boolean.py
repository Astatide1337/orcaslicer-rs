import random
import sys

rng = random.Random(int(sys.argv[1]))
for i in range(int(sys.argv[2])):
    outer = [rng.uniform(10, 60) for _ in range(3)]
    inner = [rng.uniform(1, 6) for _ in range(3)]
    delta = [rng.uniform(0.2, a-b-0.2) for a,b in zip(outer,inner)]
    if i%3 == 0:
        delta[0] += outer[0]
    if i%3 == 2:
        outer,inner = inner,outer
        delta = [-v for v in delta]
    if len(sys.argv)>3:
        delta = [a-b*0.4 for a,b in zip(outer,inner)]
    for backend in range(2):
        for op in range(3):
            print(backend,op,*outer,*inner,*delta)
