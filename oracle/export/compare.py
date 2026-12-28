#!/usr/bin/env python3
"""compare.py PREFIX [JOBS]: replays every case e2e/PREFIX* and groups the results."""
import os, sys; sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')); import limit
import json, glob, os, subprocess, sys, collections
from concurrent.futures import ThreadPoolExecutor
here = os.environ.get('ORCA_ORACLE_CACHE', os.path.expanduser('~/.cache/orcaslicer-rs')) + '/export'; exe = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))) + '/target/release/examples/plate_replay'
def run(d):
    try: r = subprocess.run([exe, d + '/plate_1.gcode', open(d + '/model').read().strip(), d + '/ours.gcode'], capture_output=True, text=True, timeout=60)
    except subprocess.TimeoutExpired: return d, 'timeout'
    line = [l for l in (r.stdout + r.stderr).splitlines() if not l.startswith(('sliced', 'warning', 'note'))]
    return d, ' '.join(line[:3])[:230] if line else 'exit %s' % r.returncode
ds = sorted(d for d in glob.glob(here + '/e2e/' + sys.argv[1] + '*') if os.path.exists(d + '/plate_1.gcode'))
ok = 0
with ThreadPoolExecutor(int(sys.argv[2]) if len(sys.argv) > 2 else 8) as ex:
    for d, m in ex.map(run, ds):
        if m.startswith('identical'): ok += 1
        else: print(os.path.basename(d), m, json.load(open(d + '/case.json')).get('options') if os.path.exists(d + '/case.json') else '')
print(ok, 'of', len(ds), 'identical')
