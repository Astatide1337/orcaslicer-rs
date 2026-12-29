#!/usr/bin/env python3
"""slicedata.py PREFIX COUNT [theirs|ours|both] compares cache exports, reloads and Linux progress messages.
Use ORCA_FIFO=1 to exercise a named pipe. The default regular file also records
the bytes written by the callback. Use a corpus of successful one-plate slices.
After a legacy comparison, use "both probe" to reduce extrusion in a copy of
the cache and prove that the result changes identically in both programs.
"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import json, subprocess, tempfile
from pathlib import Path
from settings import arguments, cache, hidden, programs, report
from slice import in_order, lines

def legacy(root, action):
    """Print.cpp reads Polyline (2D), but its v2.5.5 writer emits Polyline3."""
    def convert(value):
        if isinstance(value, list):
            for item in value: convert(item)
        elif isinstance(value, dict):
            if 'polyline' in value and isinstance(value['polyline'], list):
                if action == 'probe':
                    value['mm3_per_mm'] *= .85
                value['polyline'] = {'points': [v for p in value['polyline'] for v in p[:2]], 'arc_fitting': []}
            else:
                for item in value.values(): convert(item)
    dest = root / action / '1'
    dest.mkdir(exist_ok=True, parents=True)
    for path in (root / 'theirs' / 'data' / '1').glob('*.json'):
        item = json.loads(path.read_bytes())
        convert(item)
        (dest / path.name).write_text(json.dumps(item))
    return dest.parent

def run(source, program, action):
    root = Path(cache, 'cli', source.name, 'slicedata')
    dest = root / program / action
    data = root / ('theirs' if action == 'load' else program) / 'data'
    if action in ('legacy', 'probe'):
        data = legacy(root, action) if program == 'theirs' else root / action
    dest.mkdir(exist_ok=True, parents=True)
    data.mkdir(exist_ok=True, parents=True)
    trace = dest / 'progress'
    trace.write_bytes(b'')
    (dest / 'plate_1.gcode').unlink(missing_ok=True)
    (dest / 'result.json').unlink(missing_ok=True)
    flag = '--export-slicedata' if action == 'export' else '--load-slicedata'
    def invoke(pipe):
        args = [programs[program], '--outputdir', dest, '--pipe', pipe, flag, data,
                '--slice', '0', *arguments(str(source))]
        return subprocess.run(args, cwd=dest, env=hidden, capture_output=True, timeout=120)
    if os.getenv('ORCA_FIFO') == '1':
        with tempfile.TemporaryDirectory() as folder:
            pipe = Path(folder, 'progress')
            os.mkfifo(pipe)
            fd = os.open(pipe, os.O_RDONLY | os.O_NONBLOCK)
            try:
                result = invoke(pipe)
                trace.write_bytes(os.read(fd, 65536))
            finally:
                os.close(fd)
    else:
        result = invoke(trace)
    (dest / 'exit').write_text(str(result.returncode))
    (dest / 'log').write_bytes(result.stdout + result.stderr)
    return result.returncode

# A callback has a single pending slot. A worker can miss any intermediate
# message. Compare each delivered record to the reference protocol, including
# totals and warning contents, then compare the final notification exactly.
def progress(path):
    steps = {
        'Start to load files': 1, 'Loading files finished': 2, 'Prepare slicing': 3,
        'Slicing begins': 4, 'Slicing mesh': 5, 'Generating walls': 15,
        'Generating infill regions': 25, 'Generating infill toolpath': 35,
        'Z contouring': 40, 'Checking support necessity': 50, 'Generating support': 50,
        'Cache data loaded': 69, 'Generating skirt & brim': 70,
        'Detect overhangs for auto-lift': 71, 'Optimizing toolpath': 75,
        'Generating G-code': 80, 'Slicing finished': 100, 'All done, Success': 100,
    }
    last = -1
    warnings = []
    records = [json.loads(line) for line in path.read_text().splitlines()]
    for record in records:
        total = record['total_percent']
        index = record['plate_index']
        percent = record['plate_percent']
        if total < last or total != (int(3 + .9 * percent) if index else percent):
            raise ValueError(record)
        last = total
        if 'warning' in record:
            warnings.append(record['warning'])
        elif steps[record['message']] != percent:
            raise ValueError(record)
        if record['plate_count'] != (1 if index or total >= 4 else 0):
            raise ValueError(record)
    if records[-1] != dict(message='All done, Success', plate_index=0, plate_count=1, plate_percent=100, total_percent=100):
        raise ValueError(records[-1])
    return warnings, any(r.get('message') == 'Cache data loaded' for r in records)

def check(source, action):
    root = Path(cache, 'cli', source.name, 'slicedata')
    a, b = (root / p / action for p in ['theirs', 'ours'])
    bad = []
    if (a/'exit').read_text() != (b/'exit').read_text(): bad.append('exit')
    if in_order(report(a/'result.json')) != in_order(report(b/'result.json')): bad.append('report')
    if lines(a/'plate_1.gcode') != lines(b/'plate_1.gcode'): bad.append('G-code')
    if action == 'probe':
        baseline = lines(a.parent/'legacy'/'plate_1.gcode')
        if baseline is None or baseline == lines(a/'plate_1.gcode'):
            bad.append('modified legacy toolpaths did not change reference output')
    for dest in (a,b):
        try:
            warnings, loaded = progress(dest/'progress')
            if loaded != (action in ('legacy', 'probe')): bad.append('cache state ' + str(dest))
            data = (dest/'plate_1.gcode').read_text()
            for warning in warnings:
                if warning not in [r.get('warning') for r in map(json.loads, (a/'progress').read_text().splitlines())]:
                    bad.append('additional warning '+warning)
                # Validation emits the joined settings warnings at plate percent 0.
                # Only post-processor warnings quote a line of G-code.
                if warning.startswith('The G-code post-processor') and not any(
                        line[2:] in data for line in warning.splitlines() if line.startswith('> ')):
                    bad.append('warning without tool command')
        except (ValueError, IndexError, KeyError, OSError) as error:
            bad.append(str(error))
    if action == 'export':
        left, right = (x.parent/'data'/'1' for x in (a,b))
        files = {f.name for x in (left,right) for f in x.glob('*.json')}
        if not files: bad.append('no cache')
        for name in sorted(files):
            if not all((d/name).exists() for d in (left,right)): bad.append(name)
            elif (left/name).read_bytes() != (right/name).read_bytes(): bad.append('cache '+name)
    return bad

if __name__ == '__main__':
    prefix, count, who = sys.argv[1], int(sys.argv[2]), (sys.argv[3:] or ['both'])[0]
    cases = sorted(Path(cache,'export','e2e').glob(prefix+'*/plate_1.gcode'))[:count]
    actions = sys.argv[4:] or ['export', 'load', 'legacy']
    if not cases or len(cases) != count:
        sys.exit(f'expected {count} slices, found {len(cases)}')
    if who not in ('theirs','ours','both') or set(actions) - {'load','legacy','export','probe'}:
        sys.exit(__doc__)
    failures = 0
    for case in cases:
        source = case.parent
        for action in actions:
            for program in (['theirs','ours'] if who == 'both' else [who]):
                code = run(source, program, action)
                if code:
                    failures += 1
                    print(source.name, action, program, code, flush=True)
            if who != 'theirs':
                bad = check(source, action)
                if bad:
                    failures += 1
                    print(source.name, action, bad, flush=True)
    print(len(cases)*len(actions), 'runs per program,', 'reference only' if who == 'theirs' else f'{failures} comparison failures')
    sys.exit(bool(failures))
