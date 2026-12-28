import random

rng = random.Random(255)

def box(x, y, w, h):
    return [(x,y), (x+w,y), (x+w,y+h), (x,y+h)]

for i in range(2400):
    bed = box(-10, -10, 20, 20)
    if i % 2:
        bed.reverse()
    x, y = (rng.randint(-15, 15) for _ in range(2))
    exclude = box(x, y, rng.randint(1, 10), rng.randint(1, 10))
    areas = []
    for j in range(i % 5):
        rect = box(rng.uniform(-9, 4), rng.uniform(-9, 4), 5, 5)
        rect.reverse()
        areas.append(rect[:2] if (i+j) % 11 == 0 else rect)
    print(len(areas), *(v for p in [bed, exclude, *areas]
                         for v in [len(p), *(x for pair in p for x in pair)]))
