#!/usr/bin/env python3
"""settings.py PREFIX [JOBS]: merges the settings of every case e2e/PREFIX* with both programs and compares what they export."""
import os, sys; sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')); import limit
import glob, json, os, subprocess, sys
from concurrent.futures import ThreadPoolExecutor
repo = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
cache = os.environ.get('ORCA_ORACLE_CACHE', os.path.expanduser('~/.cache/orcaslicer-rs'))
programs = {'theirs': repo + '/scripts/reference_slice.sh', 'ours': repo + '/target/release/orca-slicer'}
# Without a display the original can never open its window.
hidden = {k: v for k, v in os.environ.items() if k not in ('DISPLAY', 'WAYLAND_DISPLAY')}
# Seconds, which differ from run to run. The original does not even set them when it stops early.
TIMES = ('prepare_time', 'export_time', 'sliced_time', 'sliced_time_with_cache')
def report(path):
    try: result = json.load(open(path))
    except OSError: return None
    for part in [result, *result.get('sliced_plates', [])]:
        for key in TIMES: part.pop(key, None)
    return result
def arguments(d):
    c = json.load(open(d + '/case.json'))
    models = open(d + '/model').read().split(';')
    return ['--arrange', '0', '--load-settings', c['machine'] + ';' + c['process'], '--load-filaments', c['filament'],
        *(f'--{k.replace("_", "-")}={v}' for k, v in c.get('options', {}).items()), *models]
def run(program, name, args):
    out = f'{cache}/cli/{name}/{program}'; os.makedirs(out, exist_ok=True)
    for f in glob.glob(out + '/*'): os.remove(f)
    r = subprocess.run([programs[program], '--outputdir', out, '--export-settings', out + '/settings.json', *args], capture_output=True, text=True, timeout=100, cwd=out, env=hidden)
    open(out + '/log', 'w').write(r.stdout + r.stderr)
    try: settings = json.load(open(out + '/settings.json'))
    except OSError: settings = {}
    return {'exit': r.returncode, 'report': report(out + '/result.json'), 'settings': settings, 'log': (r.stdout + r.stderr)[-200:]}
def compare(name, args):
    a, b = (run(p, name, args) for p in programs)
    bad = [f'{k}: {a[k]} / {b[k]}' for k in ('exit', 'report') if a[k] != b[k]]
    if bad: bad += [a['log'], b['log']]
    x, y = a['settings'], b['settings']
    bad += [f'{k}: {x.get(k)} / {y.get(k)}'[:300] for k in sorted({*x, *y}) if x.get(k) != y.get(k)]
    return name, a['exit'], bad
def main(cases, compare_case, jobs):
    """`compare_case` gives the name, the exit code and the differences of a case, or None if two runs of the original differ as well."""
    same = left = 0; codes = {}
    with ThreadPoolExecutor(jobs) as pool:
        for name, code, bad in pool.map(compare_case, cases):
            codes[code] = codes.get(code, 0) + 1; same += bad == []; left += bad is None
            if bad: print(name, len(bad), *bad[:6], sep='\n  ')
    print(f'{same} of {len(cases)} identical, {left} not compared because of random numbers, exit codes {codes}')
if __name__ == '__main__':
    dirs = sorted(d for d in glob.glob(f'{cache}/export/e2e/{sys.argv[1]}*') if os.path.exists(d + '/model'))
    main(dirs, lambda d: compare(os.path.basename(d), arguments(d)), int(sys.argv[2]) if len(sys.argv) > 2 else 6)
