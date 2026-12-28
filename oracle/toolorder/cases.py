import json
import random
import sys

count = int(sys.argv[2]) if len(sys.argv) > 2 else 1000

rng = random.Random(int(sys.argv[1]))
pick = rng.randrange
for index in range(count):
    n = pick(1, 10)
    cluster = index % 100 == 3
    if cluster:
        n = 14
    ids = range(n)
    def sample():
        return rng.sample(ids, pick(n+1))
    def limits():
        return [[i, sample()] for i in ids if not pick(4)]
    def matrix():
        scale = rng.choice([1, 4, 10, 500])
        return [[0 if i == j else pick(scale * 10) / 10 for i in ids] for j in ids]
    layers = [sample() for _ in range(pick(1, 16))]
    if cluster:
        layers = [rng.sample(ids, 4) for _ in range(5)] + [list(ids[i:i+4]) for i in range(0,n,4)]
    custom = [rng.sample(range(1, n+1), n) if row and not pick(4) else [] for row in layers]
    m = [matrix(), matrix()]
    forecast = len(layers[0]) <= 5 and n <= 5 and bool(pick(2))
    current = sample() if not cluster else []
    if index % 50 == 0:
        current = [pick(n) for _ in range(22)]
        forecast = False
    names = ["Sup.PLA", "SupXABS", "Sup-PET_G", "SupéPLA", "Sup\nPC", "PLA-S", "PA-6-S", "_-S", "Sup-S", "PLA", "", "Sup.A-S"]
    slots = [[pick(2), rng.choice(["#A0b3F4", "#00112233", ""]), rng.choice(names),
              rng.choice(["Ext", "A1", ""]), str(i), bool(pick(2))] for i in ids]
    model = [[rng.choice(["#A0b3F4", "#00112233", "#%06x" % pick(1<<24)]), rng.choice(["PLA","ABS","PET_G"]), bool(pick(2)), str(pick(n))] for _ in ids]
    print(json.dumps(dict(m=m, count=4 if n<=5 and index%3==0 else 2, switcher=index%5==0, model=model, timed=bool(pick(2)), volume=[rng.choice([0,2,3]) for _ in ids], slots=slots, ignore=bool(pick(2)), physical=[sample(),sample()], geometric=[sample(),sample()], l=rng.sample(ids, n), r=rng.sample(ids, n),
        a=limits(), b=limits(), caps=[pick(4) for _ in ids],
        groups=[[sample(), pick(n+1)] for _ in range(pick(3))],
        g=[pick(2) for _ in ids], dummy=sample(), current=current, forecast=forecast,
        layers=layers, custom=custom, start=pick(-1, n), loaded=[pick(-1,n) for _ in range(4)],
        ext=pick(-1,2), map=[pick(2) for _ in ids], nozzles=[pick(4) for _ in ids]),
        separators=(',', ':')))
