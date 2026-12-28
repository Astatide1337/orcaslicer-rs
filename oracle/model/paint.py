import random
rng = random.Random(255)
def tree(depth):
    if depth and rng.random() < .52:
        n = rng.randint(1,3)
        side = 0 if n==3 else rng.randrange(3)
        return ''.join(tree(depth-1) for _ in range(n+1)) + format(n+4*side,'X')
    s = rng.choice([0,1,2,3,17,18,32])
    if s < 3:
        return format(4*s,'X')
    if s < 18:
        return format(s-3,'X')+'C'
    return format(s-18,'X')+'FC'
for i in range(2400):
    rings = [tree(1+i%3) if rng.random()<.65 else '-' for _ in range(12)]
    if i%7==0:
        rings[1]=rng.choice(['1','C','FC','D','E'])
    print(rng.choice([0,1,2,3,17,18,32]),*rings)
