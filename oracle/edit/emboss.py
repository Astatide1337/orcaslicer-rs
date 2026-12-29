import random, sys
from pathlib import Path
rng = random.Random(int(sys.argv[1]))
font = Path.home()/".local/share/orcaslicer-rs/reference/resources/fonts/Sarabun-Medium.ttf"
for i in range(int(sys.argv[2])):
    x,y = rng.sample(range(4,95),2)
    if i%3 == 0:
        points=[(0,0),(x,0),(x,y),(0,y)]
        if rng.randrange(2):
            points.insert(3,(x//2,y//2))
        print("model",*(rng.uniform(-20,20) for _ in range(6)),rng.uniform(.01,1),len(points),*(p for v in points for p in v))
    elif i%3 == 1:
        path = f"M0 0 L{x} 0 L{x} {y} L0 {y} Z" if rng.randrange(2) else f"M0 0 C{x} 0 {x} {y} 0 {y} Z"
        print("svg",rng.randrange(1,100),rng.randrange(10,1000),f'<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><path d="{path}"/></svg>')
    else:
        print("text",font,rng.randrange(5,30),rng.randrange(-10,20),''.join(rng.choices('ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789',k=5)))

# In the replay protocol | advances the baseline and ~ advances four spaces.
# Pass a CFF font as argument 3 to exercise cubic outlines too.
for face in [font, *sys.argv[3:]]:
    for i in range(int(sys.argv[2])):
        word = '|'.join(''.join(rng.choices('abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ~',
                                           k=rng.randrange(1,7))) for _ in range(rng.randrange(2,5)))
        print('text',face,rng.randrange(5,35),rng.randrange(-10,22),word)
for i in range(int(sys.argv[2])):
    word = '|'.join(''.join(rng.choices('AgyFoT2', k=rng.randrange(1, 6))) for _ in range(3))
    print("align", font, rng.randrange(5, 30), rng.randrange(-40, 30), rng.randrange(-100, 100), i % 3, i // 3 % 3, word)
