import random,sys
rng=random.Random(int(sys.argv[1]))
for i in range(int(sys.argv[2])):
    print(i%3,(i//3)%2,(i//6)%4,rng.randrange(10),*(rng.uniform(-40,40) for _ in range(3)),
          rng.uniform(-3,3),rng.uniform(.1,8),rng.uniform(.2,14),rng.random(),rng.random(),
          rng.uniform(-3,3),rng.uniform(.1,.4),rng.uniform(.05,.3))
