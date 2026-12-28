#!/usr/bin/env python3
"""shrink.py CASE...: drops options of failing cases as long as the results still differ; leaves e2e/min_<case>."""
import os, sys; sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')); import limit
import json, os, subprocess, sys, shutil
from concurrent.futures import ThreadPoolExecutor
here = os.environ.get('ORCA_ORACLE_CACHE', os.path.expanduser('~/.cache/orcaslicer-rs')) + '/export'; repo = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
def differs(c, opts, model, d):
    shutil.rmtree(d, ignore_errors=True); os.makedirs(d)
    try:
        subprocess.run([repo + '/scripts/reference_slice.sh', '--arrange', '0', '--slice', '0', '--outputdir', d, '--load-settings', c['machine'] + ';' + c['process'],
            '--load-filaments', c['filament'], *(f'--{k.replace("_", "-")}={v}' for k, v in opts.items()), model], capture_output=True, timeout=50, cwd=d)
        if not os.path.exists(d + '/plate_1.gcode'): return None
        r = subprocess.run([repo + '/target/release/examples/plate_replay', d + '/plate_1.gcode', model, d + '/ours.gcode'], capture_output=True, text=True, timeout=60)
    except subprocess.TimeoutExpired: return None
    if r.returncode == 0: return None
    return ' '.join(l for l in (r.stdout + r.stderr).splitlines() if not l.startswith(('sliced', 'warning', 'note')))[:260]
def shrink(name):
    src = f'{here}/e2e/{name}'; c = json.load(open(src + '/case.json')); model = open(src + '/model').read().strip()
    d = f'{here}/e2e/min_{name}'; opts = dict(c['options']); size = max(1, len(opts) // 2); last = None
    while opts:
        keys = list(opts); dropped = False
        for i in range(0, len(keys), size):
            new = {k: v for k, v in opts.items() if k not in keys[i:i + size] or k == 'support_type'}
            m = differs(c, new, model, d)
            if m and new != opts: opts, last, dropped = new, m, True
        if size == 1 and not dropped: break
        size = max(1, size // 2)
    last = differs(c, opts, model, d) or last
    json.dump(dict(c, options=opts), open(d + '/case.json', 'w')); open(d + '/model', 'w').write(model)
    return name, opts, last, os.path.basename(c['process'])
with ThreadPoolExecutor(12) as ex:
    for n, o, m, p in ex.map(shrink, sys.argv[1:]): print(n, o, p, '\n   ', m, flush=True)
