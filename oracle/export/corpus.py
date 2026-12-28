#!/usr/bin/env python3
"""corpus.py SEED COUNT [JOBS [OPTIONS [FILAMENTS [TOWER [OBJECTS]]]]]: slices random system profiles and models with the official program into e2e/s<seed>_<n>. TOWER: 0, 1, type1 or type2."""
import shutil, json, os, random, subprocess, sys, time, glob
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__))); import overrides
from concurrent.futures import ThreadPoolExecutor
seed, count = int(sys.argv[1]), int(sys.argv[2]); jobs = int(sys.argv[3]) if len(sys.argv) > 3 else 6; most = int(sys.argv[4]) if len(sys.argv) > 4 else 0
filaments = int(sys.argv[5]) if len(sys.argv) > 5 else 1; tower = sys.argv[6] if len(sys.argv) > 6 else '0'; objects = int(sys.argv[7]) if len(sys.argv) > 7 else 1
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
            # The program refuses filaments whose temperatures are too far apart.
            kind = lambda k: get(fs, k, 'filament_type')
            first = rng.choice(f); f = [k for k in f if kind(k) == kind(first)]
            c['filament'] = ';'.join(fs[rng.choice(f)][0] for _ in range(filaments))
            for key in rng.sample(overrides.FILAMENTS, rng.randint(1, len(overrides.FILAMENTS))): c['options'][key] = str(rng.randint(1, filaments))
            c['options'].update(overrides.tools(rng, filaments)); c['options']['enable_prime_tower'] = tower
            if tower != '0':
                # `TOWER` may name the only type of tower to try.
                if tower in overrides.TOWERS: overrides.TOWERS = [tower]
                bed = c['bed'] if isinstance(c['bed'], list) else c['bed'].split(',')
                c['options'].update(overrides.tower(rng, filaments, bed)); c['options']['enable_prime_tower'] = '1'
            # From 1 on, replay.rs can tell from the file what was multiplied.
            c['options']['flush_multiplier'] = rng.choice(['1', '1.5', '2'])
        if objects > 1:
            c['model'] = [rng.choice(models) for _ in range(rng.randint(2, objects))]
            c['options']['print_sequence'] = rng.choice(['by layer', 'by object'])
            c['options']['print_order'] = rng.choice(['default', 'as_obj_list', 'snake', 'best_of'])
            c['options']['skirt_type'] = rng.choice(['combined', 'perobject'])
        return c
def place(c, out):
    """The model, moved to a random place near the middle of the bed."""
    files = c['model'] if isinstance(c['model'], list) else [c['model']]
    read = lambda f: [list(map(float, l.split()[1:4])) for l in open(f) if l.startswith('v ')]
    size = lambda vs: max(v[0] for v in vs) - min(v[0] for v in vs)
    sizes = [size(read(f)) for f in files]; gap = 45 if c['options'].get('print_sequence') == 'by object' else 12; left = -(sum(sizes) + gap * (len(files) - 1)) / 2
    # The command line leaves out objects beside the bed, which replay.rs does not do.
    xs = [float(q.split('x')[0]) for q in (c['bed'] if isinstance(c['bed'], list) else c['bed'].split(','))]
    if len(files) > 1 and -2 * left > max(xs) - min(xs) - 20: return []
    outs = []
    for n, (f, width) in enumerate(zip(files, sizes)):
        outs.append(out + (f'/{n}_' if len(files) > 1 else '/') + os.path.basename(f))
        place_one(c, f, outs[-1], left + width / 2); left += width + gap
    return outs
def place_one(c, model, out, right):
    vs = [list(map(float, l.split()[1:4])) for l in open(model) if l.startswith('v ')]
    bed = [tuple(map(float, q.split('x'))) for q in (c['bed'] if isinstance(c['bed'], list) else c['bed'].split(','))]
    mid = lambda ps, i: (min(q[i] for q in ps) + max(q[i] for q in ps)) / 2
    d = [round(mid(bed, i) - mid(vs, i), 2) + c['jitter'][i] + right * (i == 0) for i in range(2)]
    with open(out, 'w') as o:
        for l in open(model):
            if l.startswith('v '): v = list(map(float, l.split()[1:4])); l = f'v {v[0]+d[0]:.6f} {v[1]+d[1]:.6f} {v[2]:.6f}\n'
            o.write(l)
def hidden(c):
    """What the program leaves out of the file: a setting that only Bambu printers show, and the settings of the filaments that are nil. A nil still matters: with it, all filaments of a nozzle use the first value of a printer that lists several."""
    key = 'bed_temperature_formula'; name = c['machine']; ms = load(name[len(prof) + 1:].split('/')[0], 'machine')
    lines = [key + ' = ' + (c['options'].get(key) or get(ms, json.load(open(name))['name'], key) or 'by_highest_temp')]
    names = c['filament'].split(';'); fs = load(names[0][len(prof) + 1:].split('/')[0], 'filament')
    for key in overrides.RETRACTION:
        values = [v for v in (get(fs, json.load(open(f))['name'], key) for f in names) if v is not None]
        if values and key not in c['options'] and all(x == 'nil' for v in values for x in (v if isinstance(v, list) else v.split(','))):
            lines.append(key + ' = ' + ','.join(['nil'] * len(names)))
    return '\n'.join(lines) + '\n'
def run(args):
    n, c = args; d = f'{here}/e2e/s{seed}_{n}'; shutil.rmtree(d, ignore_errors=True); os.makedirs(d)
    json.dump(c, open(d + '/case.json', 'w')); ms = place(c, d)
    if not ms: return False
    open(d + '/model', 'w').write(';'.join(ms)); open(d + '/hidden', 'w').write(hidden(c))
    try:
        r = subprocess.run([repo + '/scripts/reference_slice.sh', '--arrange', '0', '--slice', '0', '--outputdir', d, '--load-settings', c['machine'] + ';' + c['process'],
            '--load-filaments', c['filament'], *(f'--{k.replace("_", "-")}={v}' for k, v in c['options'].items()), *ms], capture_output=True, text=True, timeout=50, cwd=d)
        out = (r.stdout + r.stderr)[-300:]
    except subprocess.TimeoutExpired: out = 'timeout'
    ok = os.path.exists(d + '/plate_1.gcode')
    if not ok: open(d + '/error', 'w').write(out)
    return ok
t = time.time(); cases = [(n, case(n)) for n in range(count)]
with ThreadPoolExecutor(jobs) as ex: res = list(ex.map(run, cases))
print(f'{sum(res)} of {count} sliced in {time.time()-t:.0f}s')
