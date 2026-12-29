#!/usr/bin/env python3
"""project.py SEED COUNT [JOBS [WAYS]]: projects that the original exports from the command lines of arrange.py, sliced by both programs.

WAYS says what else happens to each: `presets` brings other printers, processes and filaments, `options` sets single settings, `old` changes the file as if another version had written it, `update` passes the presets again, `scripts` adds G-code between layers, `switch` brings another printer with other nozzles, `skip` leaves out objects and `gcodes` reads the G-code between layers from a file. `seams` adds a precise seam modifier and a second plate to observe export warnings. `belt` marks a dedicated purge object on two-filament belt projects."""
import os, sys; sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')); import limit
import json, os, random as chance, re, shutil, subprocess, sys, zipfile
import arrange
from settings import arguments, cache, hidden, main, programs, report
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
def age(source, target, rng):
    """Copies a project with settings that no preset has any more and marks of another version."""
    version = rng.choice(['1.4.2', '1.5.9', '2.1.1', '2.2.0', '2.4.9', '2.5.9', '2.6.0', '3.0.0', None, None])
    with zipfile.ZipFile(source) as old, zipfile.ZipFile(target, 'w', zipfile.ZIP_DEFLATED) as new:
        for item in old.infolist():
            data = old.read(item)
            if item.filename == '3D/3dmodel.model' and version:
                data = re.sub(rb'(name="OrcaSlicer">)[^<]*', rb'\g<1>' + version.encode(), data)
                data = re.sub(rb'(name="Application">\w+-)[^<]*', rb'\g<1>' + version.encode(), data)
            if item.filename == 'Metadata/project_settings.config':
                c = json.loads(data); keys = sorted(c)
                for key in rng.sample(keys, rng.choice([0, 3, 30])):
                    if key not in ('nozzle_diameter', 'printable_area', 'printer_extruder_variant', 'printer_technology') and 'settings_id' not in key: del c[key]
                numbers = [k for k in sorted(c) if re.fullmatch(r'[1-9]\d*(\.\d+)?', c[k] if isinstance(c[k], str) else (c[k] or [''])[0])]
                for key in rng.sample(numbers, 12):
                    if re.search('version|size|nozzle_diameter|extruder_id|self_index|filament_id|clearance|layer_height|printable_h|line_width|colour|_map', key): continue
                    change = lambda v: str(round(float(v) * rng.choice([.9, 1.1]), 2)) if '.' in v else str(int(v) + 1)
                    c[key] = change(c[key]) if isinstance(c[key], str) else [change(v) if re.fullmatch(r'[1-9]\d*(\.\d+)?', v) else v for v in c[key]]
                if rng.random() < .3 and 'different_settings_to_system' in c: c['different_settings_to_system'] = [''] * len(c['different_settings_to_system'])
                if rng.random() < .1 and 'inherits_group' in c: c['inherits_group'] = c['inherits_group'][:rng.choice([1, 2])]
                if rng.random() < .2 and 'printable_area' in c:
                    grow = rng.choice([-20, 10, 40]); points = [[float(v) for v in p.split('x')] for p in c['printable_area']]; far = max(p[0] for p in points)
                    c['printable_area'] = [f"{x + grow * (x == far):g}x{y:g}" for x, y in points]
                if rng.random() < .1: c['extruder_clearance_radius'] = '30'
                data = json.dumps(c, indent=4).encode()
            new.writestr(item, data)
def scripts(file, rng):
    """Gives a project scripts of its own, and custom G-code between its layers."""
    with zipfile.ZipFile(file) as z: parts = {i.filename: z.read(i) for i in z.infolist()}
    c = json.loads(parts['Metadata/project_settings.config']); columns = c.get('different_settings_to_system') or [''] * (len(c['filament_settings_id']) + 2)
    def changed(column, key):
        if rng.random() < .8: columns[column] = ';'.join(sorted({*filter(None, columns[column].split(';')), key}))
    for key in ['machine_start_gcode', 'layer_change_gcode', 'machine_end_gcode', 'before_layer_change_gcode']:
        if rng.random() < .6: c[key] = c.get(key, '') + f'\n; my {key}'; changed(-1, key)
    for key in ['filament_start_gcode', 'filament_end_gcode']:
        for i in range(len(c.get(key, []))):
            if rng.random() < .5: c[key][i] += f'\n; my {key} {i}'; changed(1 + i if len(c[key]) == len(columns) - 2 else 1, key)
    c['different_settings_to_system'] = columns; parts['Metadata/project_settings.config'] = json.dumps(c, indent=4).encode()
    kinds = [(4, '; mine'), (1, ''), (4, 'M117 mine')]
    layers = ''.join(f'<layer top_z="{z}" type="{t}" extruder="1" color="" extra="{e}" gcode="{e or "M601"}"/>\n' for z, (t, e) in zip([.6, 1.2, 1.8], kinds))
    parts['Metadata/custom_gcode_per_layer.xml'] = f'<?xml version="1.0" encoding="utf-8"?>\n<custom_gcodes_per_layer>\n<plate>\n<plate_info id="1"/>\n{layers}<mode value="SingleExtruder"/>\n</plate>\n</custom_gcodes_per_layer>\n'.encode()
    with zipfile.ZipFile(file, 'w', zipfile.ZIP_DEFLATED) as z:
        for name, data in parts.items(): z.writestr(name, data)
def columns(file, rng):
    """Gives the objects of a project settings that have a value for each nozzle variant."""
    with zipfile.ZipFile(file) as z: parts = {i.filename: z.read(i) for i in z.infolist()}
    c = json.loads(parts['Metadata/project_settings.config']); n = len(c.get('print_extruder_variant', [''])); name = 'Metadata/model_settings.config'
    def some(match):
        out = match[0]
        for key, values in {'outer_wall_speed': ['41', '52', 'nil'], 'small_perimeter_speed': ['40%', '33', '10000', 'nil'], 'enable_overhang_speed': ['0', '1', 'nil'], 'top_solid_infill_flow_ratio': ['0.9', '1.1', 'nil'], 'default_acceleration': ['1500', '2500']}.items():
            if rng.random() < .4: out += f'<metadata key="{key}" value="{",".join(rng.choice(values) for _ in range(n))}"/>'.encode()
        return out
    parts[name] = re.sub(rb'<(object|part) id="[^>]*>', some, parts[name])
    with zipfile.ZipFile(file, 'w', zipfile.ZIP_DEFLATED) as z:
        for part, data in parts.items(): z.writestr(part, data)
def numbers(file):
    """The numbers of the instances that a project names."""
    with zipfile.ZipFile(file) as z: return re.findall(r'"identify_id" value="(\d+)"', z.read('Metadata/model_settings.config').decode())
def gcodes(file, rng):
    """A file for --load-custom-gcodes, now and then a broken one."""
    item = lambda: {'type': rng.choice(['ColorChange', 'PausePrint', 'ToolChange', 'Template', 'Custom', 'Custom', 'Other']), 'print_z': rng.choice([.6, 1.2, 1.8, 2.4, 3, 1, 99]), 'color': rng.choice(['', '#FF0000']), 'extruder': rng.choice([1, 1, 2, 3]), 'extra': rng.choice(['; mine', 'M117 mine', ''])}
    c = {'mode': rng.choice(['SingleExtruder', 'MultiAsSingle', 'MultiExtruder', 'Other']), 'gcodes': sorted((item() for _ in range(rng.randrange(5))), key=lambda i: i['print_z'])}
    broken = rng.randrange(16)
    if broken < 2: del c[['mode', 'gcodes'][broken]]
    if broken in (2, 3, 4) and c['gcodes']: del c['gcodes'][0][rng.choice(['type', 'print_z', 'color', 'extruder', 'extra'])]
    if broken in (5, 6) and c['gcodes']: c['gcodes'][0][rng.choice(['type', 'print_z', 'color', 'extruder', 'extra'])] = rng.choice(['1', 1, 1.7, None, True, [], {}])
    text = json.dumps(c)
    if broken == 7: text = text[:-rng.randrange(1, 20)]
    if broken == 8: text += rng.choice([' x', '{}', '\n'])
    if broken == 9: text = rng.choice(['', '[]', 'null', '{"gcodes": 3}', '{"gcodes": null}', '{"gcodes": {}}', '{"gcodes": {"a": 1}}'])
    if broken == 11: text = '\ufeff' + text
    if broken != 10: open(file, 'w').write(text)
def others(rng, ways, slicing, case):
    """Options that change a project."""
    out = []
    if 'switch' in ways:
        dirs = [d for d in sorted(arrange.glob.glob(f'{cache}/export/e2e/s8[0-9]*')) if os.path.exists(d + '/plate_1.gcode') and '/BBL/' in open(d + '/case.json').read()]
        machine, process = (a := arguments(rng.choice(dirs)))[a.index('--load-settings') + 1].split(';')
        out += ['--load-settings', ';'.join([machine] + [process] * (rng.random() < .3))]
    if 'presets' in ways:
        dirs = [d for d in sorted(arrange.glob.glob(f'{cache}/export/e2e/s*')) if os.path.exists(d + '/plate_1.gcode')]
        other = arguments(rng.choice(dirs)); at = lambda k: other[other.index(k) + 1]
        machine, process = at('--load-settings').split(';')
        kind = rng.choice(['machine', 'process', 'both', 'both', 'filament', 'filament', 'filaments', 'all'])
        if kind in ('machine', 'process', 'both', 'all'): out += ['--load-settings', ';'.join({'machine': [machine], 'process': [process]}.get(kind, [machine, process]))]
        if kind in ('filament', 'filaments', 'all'): out += ['--load-filaments', ';'.join(at('--load-filaments').split(';')[:1 if kind == 'filament' else 9])]
    if 'update' in ways:
        # The presets that the project was made with, and now and then one that it does not know.
        own = arrange.case(*case); at = lambda k: own[own.index(k) + 1].split(';')
        out.append('--uptodate'); settings = [f for f in at('--load-settings') if rng.random() < .7]; filaments = at('--load-filaments')
        if rng.random() < .1: settings.append(filaments[0])
        if settings: out += ['--uptodate-settings', ';'.join(settings)]
        if rng.random() < .1: filaments.append(filaments[0])
        if rng.random() < .6: out += ['--uptodate-filaments', ';'.join(filaments)]
    if 'scripts' in ways and rng.random() < .7 or 'update' in ways and rng.random() < .4: out.append('--skip-modified-gcodes')
    if 'options' in ways:
        for key, values in {'layer-height': ['0.18'], 'print-sequence': ['by object', 'by layer'], 'wall-loops': ['4'], 'filament-colour': ['#FF0000', '#FF0000;#00FF00'], 'enable-prime-tower': ['1', '0'],
            'sparse-infill-density': ['31%'], 'nozzle-temperature': ['201'], 'spiral-mode': ['1'], 'extruder-clearance-radius': ['20', '80'], 'curr-bed-type': ['Cool Plate']}.items():
            if rng.random() < .15: out.append(f'--{key}={rng.choice(values)}')
        for key, values in {'repetitions': '1234', 'orient': '01', 'scale': ['1.2'], 'rotate': ['30'], 'enable-timelapse': [None], 'allow-newer-file': [None], 'allow-rotations': [None]}.items():
            if rng.random() < .12 and (key != 'repetitions' or slicing == 1): v = rng.choice(values); out += [f'--{key}'] + [v] * (v is not None)
    return out
def run(program, d, args):
    out = f'{d}/{program}'; shutil.rmtree(out, ignore_errors=True); os.makedirs(out)
    r = subprocess.run([programs[program], '--outputdir', out, *args, d + '/x.3mf'], capture_output=True, text=True, env=hidden, cwd=out, timeout=200)
    open(out + '/log', 'w').write(r.stdout + r.stderr)
    return r.returncode, in_order(report(out + '/result.json')), {f: lines(f'{out}/{f}') for f in os.listdir(out) if f.endswith('.gcode')}, r.stderr[-200:]
def seam_project(seed, n):
    """Export two identical parts and turn one into a precise seam modifier.
    The CLI collects export warnings at the start of the next plate.
    """
    rng = chance.Random(f'{seed} {n}')
    pattern = os.environ.get('ORCA_CASES', 's9303_')
    dirs = sorted(d for d in arrange.glob.glob(f'{cache}/export/e2e/{pattern}*')
                  if os.path.exists(d + '/plate_1.gcode'))
    source = rng.choice(dirs)
    d = f'{cache}/cli/projects/s{seed}_{n}/seams'
    shutil.rmtree(d, ignore_errors=True)
    os.makedirs(d)
    args = arguments(source)
    args = [a for a in args if not a.startswith('--bed-exclude-volumes=')]
    path = d + '/x.3mf'
    subprocess.run([programs['theirs'], '--outputdir', d, '--export-3mf', 'x.3mf', '--assemble', *args, args[-1]],
                   capture_output=True, env=hidden, cwd=d, timeout=200, check=True)
    with zipfile.ZipFile(path) as z:
        parts = {i.filename: z.read(i) for i in z.infolist()}
    model, settings = '3D/3dmodel.model', 'Metadata/model_settings.config'
    config = json.loads(parts['Metadata/project_settings.config'])
    xs = [float(p.split('x')[0]) for p in config['printable_area']]
    stride = 1.2 * int(max(xs) - min(xs))
    xml = parts[model].decode()
    item = re.search(r'<item [^>]+/>', xml)[0]
    transform = re.search(r'transform="([^"]+)"', item)[1]
    values = transform.split()
    values[9] = str(float(values[9]) + stride)
    copy = re.sub(r' p:UUID="[^"]+"', '', item.replace(transform, ' '.join(values)))
    parts[model] = xml.replace(item, item + '\n  ' + copy).encode()
    xml = parts[settings].decode()
    plate = re.search(r'<plate>.*?</plate>', xml, re.S)[0]
    copy = plate.replace('key="plater_id" value="1"', 'key="plater_id" value="2"')
    copy = copy.replace('key="instance_id" value="0"', 'key="instance_id" value="1"')
    copy = re.sub(r'key="identify_id" value="[0-9]+"', 'key="identify_id" value="10000"', copy)
    xml = xml.replace(plate, plate + '\n  ' + copy)
    start = xml.rindex('subtype="normal_part">')
    mode = rng.choice(['center', 'left', 'right', 'blocked'])
    modifier = f'subtype="modifier_part">\n      <metadata key="precise_seam_type" value="precise_seam_{mode}"/>'
    parts[settings] = (xml[:start] + xml[start:].replace('subtype="normal_part">', modifier, 1)).encode()
    with zipfile.ZipFile(path, 'w', zipfile.ZIP_DEFLATED) as z:
        for name, data in parts.items():
            z.writestr(name, data)
    return d, ['--slice', '0', '--arrange', '0']

def belt_project(seed, n):
    """Mark the second model of a two-filament belt project as the managed purge object."""
    rng = chance.Random(f'{seed} {n}')
    pattern = os.environ.get('ORCA_CASES', 's72642_')
    dirs = sorted(d for d in arrange.glob.glob(f'{cache}/export/e2e/{pattern}*')
                  if os.path.exists(d + '/plate_1.gcode') and ';' in open(d + '/model').read())
    source = dirs[n % len(dirs)]
    d = f'{cache}/cli/projects/s{seed}_{n}/belt'
    shutil.rmtree(d, ignore_errors=True)
    os.makedirs(d)
    args = [a for a in arguments(source) if not a.startswith(('--print-sequence=', '--skirt-loops=', '--brim-type=', '--brim-width='))]
    args[2:2] = ['--enable-belt-purge-tower=1', '--print-sequence=by layer',
                 '--skirt-loops=' + str(rng.randrange(3)), '--brim-width=%.2f' % rng.uniform(1, 5), '--brim-type=' + rng.choice(['no_brim', 'outer_only'])]
    path = d + '/x.3mf'
    subprocess.run([programs['theirs'], '--outputdir', d, '--export-3mf', 'x.3mf', *args],
                   capture_output=True, env=hidden, cwd=d, timeout=200, check=True)
    with zipfile.ZipFile(path) as z:
        parts = {i.filename: z.read(i) for i in z.infolist()}
    name = 'Metadata/model_settings.config'
    xml = parts[name].decode()
    objects = list(re.finditer(r'<object [^>]*>', xml))
    start = objects[1].end()
    parts[name] = (xml[:start] + '\n    <metadata key="belt_purge_tower_object" value="1"/>' + xml[start:]).encode()
    with zipfile.ZipFile(path, 'w', zipfile.ZIP_DEFLATED) as z:
        for name, data in parts.items():
            z.writestr(name, data)
    return d, ['--slice', '0', '--arrange', '0']

def prepare(seed, n, ways=()):
    if ways == ('belt',): return belt_project(seed, n)
    """The folder of a case with its project, and what the command lines say besides it."""
    if ways == ('seams',): return seam_project(seed, n)
    d = make(seed, n); rng = chance.Random(f'{seed} {n} {ways}')
    if not os.path.exists(d + '/x.3mf'): return None, []
    args = [['--slice', '0'], ['--slice', '1'], ['--slice', '0', '--export-settings', 'all.json'], ['--slice', '2'], ['--slice', '0', '--arrange', '1']][n % 5] + others(rng, ways, n % 5, (seed, n))
    if ways:
        whole, d = d, f'{d}/{"_".join(ways)}'; os.makedirs(d, exist_ok=True)
        if 'old' in ways: age(whole + '/x.3mf', d + '/x.3mf', rng)
        else: shutil.copy(whole + '/x.3mf', d + '/x.3mf')
        if 'scripts' in ways: scripts(d + '/x.3mf', rng)
        if 'switch' in ways: columns(d + '/x.3mf', rng)
        if 'skip' in ways: args += ['--skip-objects', ','.join(rng.choice(numbers(d + '/x.3mf') or ['5']) if rng.random() < .85 else rng.choice(['0', '7']) for _ in range(rng.choice([1, 1, 2, 4])))]
        if 'gcodes' in ways: gcodes(d + '/gcodes.json', rng); args += ['--load-custom-gcodes', d + '/gcodes.json']
    return d, args
def compare(seed, n, ways=()):
    name = f's{seed}_{n}'; d, args = prepare(seed, n, ways)
    if not d: return name, 'no project', None
    a, b = run('theirs', d, args), run('ours', d, args); bad = []
    if a[0] != b[0]: bad.append(f'exit: {a[0]} / {b[0]}')
    if a[1] != b[1]: bad += [f'{k}: {(a[1] or {}).get(k)} / {(b[1] or {}).get(k)}'[:500] for k in {*(a[1] or {}), *(b[1] or {})} if (a[1] or {}).get(k) != (b[1] or {}).get(k)]
    if set(a[2]) != set(b[2]): bad.append(f'files: {sorted(a[2])} / {sorted(b[2])}')
    settings = [report(f'{d}/{p}/all.json') for p in ['theirs', 'ours']]
    if settings[0] != settings[1]: x, y = (v or {} for v in settings); bad += [f'settings: {len(x)} / {len(y)} values'] + [f'{k}: {x.get(k)} / {y.get(k)}'[:300] for k in {**x, **y} if x.get(k) != y.get(k)][:20]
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
    main([(seed, n) for n in range(count)], lambda c: compare(*c, tuple(sys.argv[4:])), int(sys.argv[3]) if len(sys.argv) > 3 else 5)
