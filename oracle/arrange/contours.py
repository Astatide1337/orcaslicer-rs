#!/usr/bin/env python3
"""contours.py SEED COUNT STEP REPLAY: packs random selections of the real outlines in step.txt (and in the files named after REPLAY) on random beds with the original (STEP, built by step.sh) and with ours (REPLAY, the example arrange_step), and prints the requests whose places differ."""
import os, sys; sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')); import limit
import math, random, subprocess, sys
from concurrent.futures import ThreadPoolExecutor

def items(line):
    w = line.split(); beds, count, fixed = map(int, w[1:4]); i = 10 + 2 * beds; out = []
    for _ in range(count + fixed):
        n = int(w[i + 7]); out.append(w[i:i + 8 + 2 * n]); i += 8 + 2 * n
    return out[:count], out[count:]
def request(rng, pool, fixed):
    size = rng.choice([180, 220, 256, 300, 350, 420]) * 1000000; kind = rng.choice(['box', 'box', 'box', 'circle', 'irregular', 'notch'])
    if kind == 'box': bed = [(0, 0), (size, 0), (size, size), (0, size)]
    elif kind == 'circle': bed = [(round(size / 2 * math.cos(a * math.tau / 72)), round(size / 2 * math.sin(a * math.tau / 72))) for a in range(72)]
    else: bed = [(0, 0), (size, 0), (size, size * 3 // 4), (size * 3 // 4, size), (0, size)]
    if kind == 'notch':
        a, b, h = sorted([rng.uniform(.2, .8), rng.uniform(.2, .8)]) + [rng.uniform(.3, .9)]
        bed = [(0, 0), (size, 0), (size, size), (int(size * b), size), (int(size * b), int(size * h)), (int(size * a), int(size * h)), (int(size * a), size), (0, size)]
    seq = rng.random() < .5; chosen = []
    for _ in range(rng.randint(1, 7)):
        a = list(rng.choice(pool)); a[0] = '0'; a[1] = str(rng.choice([1000000, 4500000, 20000500, 32500500]) if rng.random() < .5 else int(a[1]))
        a[2] = str(rng.choice([float(a[2]), rng.uniform(1, 200)])); a[6] = str(rng.choice([1, 1, 1, 2, 3]))
        if rng.random() < .1: r = rng.randint(5, 60) * 1000000; a[7:] = ['3', *map(str, [-r, -r, r, -r, 0, r])] + a[8 + 2 * int(a[7]):]
        chosen += [a] * rng.choice([1, 1, 1, 2, 4])
    more = [f for f in fixed if rng.random() < .1][:1] if kind == 'box' else []
    head = ['-5', len(bed), len(chosen), len(more), int(seq), int(rng.random() < .6), rng.choice([200, 250, 350]), rng.choice([20, 36, 60]), rng.choice([90, 140]), int(rng.random() < .8)]
    return ' '.join(map(str, head + [v for p in bed for v in p] + [v for a in chosen + more for v in a]))
def run(program, lines):
    parts = [lines[i::6] for i in range(6)]
    one = lambda part: [l[l.index('RESULT'):] for l in subprocess.run([program], input='\n'.join(part) + '\n', capture_output=True, text=True).stdout.split('\n') if 'RESULT' in l]
    with ThreadPoolExecutor(int(os.environ.get('ORCA_JOBS', '6'))) as pool: done = list(pool.map(one, parts))
    return [done[i % 6][i // 6] if i // 6 < len(done[i % 6]) else 'missing' for i in range(len(lines))]
if __name__ == '__main__':
    seed, count, step, replay = int(sys.argv[1]), int(sys.argv[2]), sys.argv[3], sys.argv[4]
    known = [l.split('\t')[0] for f in ['oracle/arrange/step.txt', *sys.argv[5:]] for l in open(f) if l.startswith('-5 ')]
    pool, fixed = [], []
    for line in known: a, b = items(line); pool += a; fixed += b
    pool = [list(a) for a in sorted({tuple(a) for a in pool})]; fixed = [list(a) for a in sorted({tuple(a) for a in fixed})]
    rng = random.Random(seed); lines = [request(rng, pool, fixed) for _ in range(count)]
    theirs, ours = run(step, lines), run(replay, lines); bad = [i for i in range(count) if theirs[i] != ours[i]]
    for i in bad: print(f'{lines[i]}\t{theirs[i]}\t{ours[i]}')
    print(f'{count - len(bad)} of {count} identical', file=sys.stderr); sys.exit(bool(bad))
