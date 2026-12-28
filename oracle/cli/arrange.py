#!/usr/bin/env python3
"""arrange.py SEED COUNT [JOBS] [N]: places random models with the settings of random cases of e2e, slices all plates with both programs and compares every file. N runs only that case. ORCA_PARTS=1 makes one object of the models."""
import os, sys; sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')); import limit
import glob, os, random, shutil, subprocess, sys
from settings import arguments, cache, hidden, main, programs, report
from slice import in_order, lines, random as has_random
models = [m for m in sorted(glob.glob(os.path.expanduser('~/.local/share/orcaslicer-rs/reference/tests/data/*.obj')))]
def case(seed, n):
    rng = random.Random(f'{seed} {n}'); dirs = sorted(d for d in glob.glob(f'{cache}/export/e2e/{os.environ.get("ORCA_CASES", "s")}*') if os.path.exists(d + '/plate_1.gcode'))
    args = arguments(rng.choice(dirs)); args = [a for a in args[2:] if not a.endswith('.obj')]
    count = rng.choice([1, 1, 2, 2, 3, 4]); few = len(args[args.index('--load-filaments') + 1].split(';'))
    if rng.random() < .6: args.append('--clone-objects=' + ','.join(str(rng.choice([1, 1, 2, 3, 6])) for _ in range(count)))
    if few > 1 and rng.random() < .7 or rng.random() < .1: args.append('--load-filament-ids=' + ','.join(str(rng.randint(0, few)) for _ in range(count)))
    for key, chance in (('allow-rotations', .4), ('allow-multicolor-oneplate', .5), ('avoid-extrusion-cali-region', .2), ('align-to-y-axis', .2), ('enable-timelapse', .1)):
        if rng.random() < chance: args.append('--' + key)
    if rng.random() < .3: args += ['--scale', str(rng.choice([.5, 1.5, 2.5]))]
    if rng.random() < .3: args += ['--rotate', str(rng.randint(-180, 180))]
    if rng.random() < .2: args += ['--orient', '1']
    if rng.random() < .3: args.append('--print-sequence=by object')
    if os.environ.get('ORCA_PARTS'):
        # All models become parts of one object, and gradients of mixed filaments may run through each part.
        args = [a for a in args if not a.startswith(('--clone-objects', '--load-filament-ids'))] + ['--assemble', '--filament-mixed-gradient-per-part=' + ','.join(rng.choice('011') for _ in range(few))]
        for key, value in (('filament-mixed-gradient', ','.join('1' * few)), ('enable-mixed-color-sublayer', '1')):
            args = [f'--{key}={value}' if a.startswith(f'--{key}=') and rng.random() < .8 else a for a in args]
        count = rng.choice([2, 2, 3])
    return ['--export-statistics', '--slice', '0', '--outputdir', 'out', *args, *(rng.choice(models) for _ in range(count))]
def run(program, seed, n):
    d = f'{cache}/cli/arrange/s{seed}_{n}/{program}'; shutil.rmtree(d, ignore_errors=True); os.makedirs(d + '/out')
    r = subprocess.run([programs[program], *case(seed, n)], capture_output=True, text=True, timeout=60, cwd=d, env=hidden)
    open(d + '/log', 'w').write(r.stdout + r.stderr)
    return r.returncode, in_order(report(d + '/out/result.json')) or {}, {os.path.basename(f): lines(f) for f in glob.glob(d + '/out/plate_*')}
def compare(seed, n):
    try: a, b = run('theirs', seed, n), run('ours', seed, n)
    except subprocess.TimeoutExpired as e: return f's{seed}_{n}', None, ['timeout ' + str(e.cmd[0])]
    bad = [f'exit {a[0]} / {b[0]}'] if a[0] != b[0] else []
    bad += [f'{k}: {a[1].get(k)} / {b[1].get(k)}'[:500] for k in sorted({*a[1], *b[1]}) if a[1].get(k) != b[1].get(k)]
    if a[2].keys() != b[2].keys(): bad.append(f'files {sorted(a[2])} / {sorted(b[2])}')
    unsure = False
    for f in sorted(a[2].keys() & b[2].keys()):
        x, y = a[2][f], b[2][f]
        if x == y: continue
        if has_random(x) or has_random(a[2].get(f.replace('.statistics.json', '.gcode'), [])): unsure = True; continue
        bad.append(f'{f}: {len(x)} / {len(y)} lines, line ' + next((f'{i + 1}: {p[:90]} / {q[:90]}' for i, (p, q) in enumerate(zip(x, y)) if p != q), 'count'))
    return f's{seed}_{n}', a[0], bad or (None if unsure else [])
if __name__ == '__main__':
    seed, count = int(sys.argv[1]), int(sys.argv[2])
    todo = [int(sys.argv[4])] if len(sys.argv) > 4 else range(count)
    main(todo, lambda n: compare(seed, n), int(sys.argv[3]) if len(sys.argv) > 3 else 6)
