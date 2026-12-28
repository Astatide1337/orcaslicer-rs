import random
rng = random.Random(255)
def matrix(i):
    return [float(row==col) if i==0 else rng.uniform(-2,2)
            for row in range(3) for col in range(4)]
for i in range(2000):
    n,k = i%4+1,i//4%3+1
    row = [n,k,i%5]
    for _ in range(n):
        row.extend(rng.uniform(1,120) for _ in range(3))
        row.extend(matrix(i))
    for _ in range(k):
        row.extend(matrix(i))
    for _ in range(n+k):
        row.extend([rng.random()*100,rng.randrange(6),rng.randrange(7)])
    print(*row)
