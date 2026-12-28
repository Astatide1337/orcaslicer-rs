#!/usr/bin/env python3
"""project.py SEED COUNT [JOBS]: projects that the original exports from the command lines of arrange.py, sliced by both programs."""
import os, shutil, subprocess, sys
import arrange
from settings import cache, hidden, main, programs, report
from slice import in_order, lines, random
def make(seed, n):
    """The project of a case, made by the original once."""
    d = f'{cache}/cli/projects/s{seed}_{n}'
    if not os.path.exists(d + '/done'):
        shutil.rmtree(d, ignore_errors=True); os.makedirs(d)
        a = [x for x in arrange.case(seed, n) if x != '--export-statistics']
        for key in ['--slice', '--outputdir']: i = a.index(key); del a[i:i + 2]
        subprocess.run([programs['theirs'], '--outputdir', d, '--export-3mf', 'x.3mf', *a], capture_output=True, env=hidden, cwd=d, timeout=200)
        open(d + '/done', 'w')
    return d
def run(program, d, args):
    out = f'{d}/{program}'; shutil.rmtree(out, ignore_errors=True); os.makedirs(out)
    r = subprocess.run([programs[program], '--outputdir', out, *args, d + '/x.3mf'], capture_output=True, text=True, env=hidden, cwd=out, timeout=200)
    open(out + '/log', 'w').write(r.stdout + r.stderr)
    return r.returncode, in_order(report(out + '/result.json')), {f: lines(f'{out}/{f}') for f in os.listdir(out) if f.endswith('.gcode')}, r.stderr[-200:]
def compare(seed, n):
    d = make(seed, n); name = f's{seed}_{n}'
    if not os.path.exists(d + '/x.3mf'): return name, 'no project', None
    args = [['--slice', '0'], ['--slice', '1'], ['--slice', '0', '--export-settings', 'all.json'], ['--slice', '2'], ['--slice', '0', '--arrange', '1']][n % 5]
    a, b = run('theirs', d, args), run('ours', d, args); bad = []
    if a[0] != b[0]: bad.append(f'exit: {a[0]} / {b[0]}')
    if a[1] != b[1]: bad += [f'{k}: {(a[1] or {}).get(k)} / {(b[1] or {}).get(k)}'[:500] for k in {*(a[1] or {}), *(b[1] or {})} if (a[1] or {}).get(k) != (b[1] or {}).get(k)]
    if set(a[2]) != set(b[2]): bad.append(f'files: {sorted(a[2])} / {sorted(b[2])}')
    settings = [report(f'{d}/{p}/all.json') for p in ['theirs', 'ours']]
    if settings[0] != settings[1]: bad += [f'{k}: {settings[0].get(k)} / {(settings[1] or {}).get(k)}'[:300] for k in settings[0] if settings[0].get(k) != (settings[1] or {}).get(k)][:20]
    for f in sorted({*a[2]} & {*b[2]}):
        x, y = a[2][f], b[2][f]
        if x == y: continue
        if random(x) and not bad: return name, 'random numbers', None
        i = next((i for i, (p, q) in enumerate(zip(x, y)) if p != q), min(len(x), len(y)))
        bad.append(f'{f} line {i}: {x[i:i+1]} / {y[i:i+1]}'[:300])
    if bad: bad.append(f'{args} {b[3]}')
    return name, a[0], bad
if __name__ == '__main__':
    seed, count = int(sys.argv[1]), int(sys.argv[2])
    main([(seed, n) for n in range(count)], lambda c: compare(*c), int(sys.argv[3]) if len(sys.argv) > 3 else 5)
