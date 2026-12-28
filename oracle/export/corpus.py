#!/usr/bin/env python3
"""corpus.py SEED COUNT [JOBS [OPTIONS [FILAMENTS [TOWER]]]]: slices random system profiles and models with the official program into e2e/s<seed>_<n>."""
import shutil, json, os, random, subprocess, sys, time, glob
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__))); import overrides
from concurrent.futures import ThreadPoolExecutor
seed, count = int(sys.argv[1]), int(sys.argv[2]); jobs = int(sys.argv[3]) if len(sys.argv) > 3 else 6; most = int(sys.argv[4]) if len(sys.argv) > 4 else 0
filaments = int(sys.argv[5]) if len(sys.argv) > 5 else 1; tower = sys.argv[6] if len(sys.argv) > 6 else '0'
root = os.path.expanduser('~/.local/share/orcaslicer-rs'); prof = root + '/reference/resources/profiles'
here = os.environ.get('ORCA_ORACLE_CACHE', os.path.expanduser('~/.cache/orcaslicer-rs')) + '/export'; rng = random.Random(seed); repo = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
models = [m for m in sorted(glob.glob(root + '/reference/tests/data/*.obj'))]
def load(vendor, kind):
    out = {}
    for f in glob.glob(f'{prof}/{vendor}/{kind}/**/*.json', recursive=True):
        try: j = json.load(open(f))
        except Exception: continue
        out[j.get('name')] = (f, j)
    return out
def get(items, name, key):
    while name in items:
        j = items[name][1]
        if key in j: return j[key]
        name = j.get('inherits')
vendors = sorted(d for d in os.listdir(prof) if os.path.isdir(f'{prof}/{d}/machine') and d != 'BBL')
cache = {}
def case(n):
    while True:
        v = rng.choice(vendors)
        if v not in cache: cache[v] = [load(v, k) for k in ('machine', 'process', 'filament')]
        ms, ps, fs = cache[v]
        good = lambda items: [k for k, (f, j) in items.items() if j.get('instantiation') == 'true']
        machines = good(ms)
        if not machines: continue
        m = rng.choice(machines)
        if len(get(ms, m, 'nozzle_diameter') or [1]) > 1: continue
        fit = lambda items: [k for k in good(items) if m in (get(items, k, 'compatible_printers') or [])]
        if (most or filaments > 1) and get(ms, m, 'belt_printer') == '1': continue
        p, f = fit(ps), fit(fs)
        if not p or not f: continue
        c = dict(machine=ms[m][0], process=ps[rng.choice(p)][0], filament=fs[rng.choice(f)][0], model=rng.choice(models),
            bed=get(ms, m, 'printable_area') or ['0x0', '200x200'], options=overrides.pick(rng, most) if most else {}, jitter=[round(rng.uniform(-9, 9), 3) for _ in range(2)])
        if filaments > 1:
            c['filament'] = ';'.join(fs[rng.choice(f)][0] for _ in range(filaments))
            for key in rng.sample(overrides.FILAMENTS, rng.randint(1, len(overrides.FILAMENTS))): c['options'][key] = str(rng.randint(1, filaments))
            c['options']['enable_prime_tower'] = tower
        return c
def place(c, out):
    """The model, moved to a random place near the middle of the bed."""
    vs = [list(map(float, l.split()[1:4])) for l in open(c['model']) if l.startswith('v ')]
    bed = [tuple(map(float, q.split('x'))) for q in (c['bed'] if isinstance(c['bed'], list) else c['bed'].split(','))]
    mid = lambda ps, i: (min(q[i] for q in ps) + max(q[i] for q in ps)) / 2
    d = [round(mid(bed, i) - mid(vs, i), 2) + c['jitter'][i] for i in range(2)]
    with open(out, 'w') as o:
        for l in open(c['model']):
            if l.startswith('v '): v = list(map(float, l.split()[1:4])); l = f'v {v[0]+d[0]:.6f} {v[1]+d[1]:.6f} {v[2]:.6f}\n'
            o.write(l)
def run(args):
    n, c = args; d = f'{here}/e2e/s{seed}_{n}'; shutil.rmtree(d, ignore_errors=True); os.makedirs(d)
    json.dump(c, open(d + '/case.json', 'w')); m = d + '/' + os.path.basename(c['model']); place(c, m); open(d + '/model', 'w').write(m)
    try:
        r = subprocess.run([repo + '/scripts/reference_slice.sh', '--arrange', '0', '--slice', '0', '--outputdir', d, '--load-settings', c['machine'] + ';' + c['process'],
            '--load-filaments', c['filament'], *(f'--{k.replace("_", "-")}={v}' for k, v in c['options'].items()), m], capture_output=True, text=True, timeout=50, cwd=d)
        out = (r.stdout + r.stderr)[-300:]
    except subprocess.TimeoutExpired: out = 'timeout'
    ok = os.path.exists(d + '/plate_1.gcode')
    if not ok: open(d + '/error', 'w').write(out)
    return ok
t = time.time(); cases = [(n, case(n)) for n in range(count)]
with ThreadPoolExecutor(jobs) as ex: res = list(ex.map(run, cases))
print(f'{sum(res)} of {count} sliced in {time.time()-t:.0f}s')
