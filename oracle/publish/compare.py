"""Random published selections through the C++ and Rust rules: compare.py REFERENCE RUST SEED COUNT [import] [FIXTURE]
FIXTURE keeps the requests with the answers of the C++ program."""
import json
import random
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

ref, rust, seed, count = sys.argv[1], sys.argv[2], int(sys.argv[3]), int(sys.argv[4])
rng = random.Random(seed)
DRIVES, VOLUMES = ['Direct Drive', 'Bowden'], ['Standard', 'High Flow', 'Hybrid', 'TPU High Flow']
number = lambda: str(rng.randrange(1, 400) / 10)
VARIANT = {'filament_max_volumetric_speed': number, 'nozzle_temperature': lambda: str(rng.randrange(180, 300)),
           'filament_flow_ratio': lambda: str(rng.randrange(80, 120) / 100),
           'filament_retraction_length': lambda: rng.choice(['nil', number()]),
           'filament_z_hop_types': lambda: rng.choice(['nil', 'Auto Lift', 'Spiral Lift'])}
SLOT = {'filament_cost': number, 'filament_density': number, 'filament_soluble': lambda: rng.choice('01'),
        'fan_max_speed': lambda: str(rng.randrange(101)), 'filament_is_mixed': lambda: rng.choice('01'),
        'filament_mixed_components': lambda: rng.choice(['1,2', '"2,3"', ''])}
PROCESS_VARIANT = {'outer_wall_speed': number, 'inner_wall_speed': number, 'travel_speed': number}
PROCESS = {'layer_height': '0.24', 'enable_support': '1', 'sparse_infill_density': '35%', 'brim_type': 'no_brim',
           'initial_layer_line_width': '110%', 'bogus_key': None}
PRINTER = {'retraction_length': number, 'z_hop': number, 'wipe': lambda: rng.choice('01'),
           'z_hop_types': lambda: rng.choice(['Auto Lift', 'Normal Lift']), 'retract_before_wipe': lambda: f'{rng.randrange(101)}%'}
STRUCTURAL = {'compatible_printers': 'A;B', 'compatible_prints_condition': 'layer_height>0.1', 'inherits': 'Parent'}


def variant():
    return f'{rng.choice(DRIVES)} {rng.choice(VOLUMES[:2] + VOLUMES[3:])}'


def keep(p=.93):
    return rng.random() < p


def case():
    slots, extruders = rng.randrange(1, 6), rng.randrange(1, 4)
    widths = [rng.choice([1, 1, 2, 3]) for _ in range(slots)]
    if rng.random() < .3:
        widths = [1] * slots
    index = [s + 1 for s, w in enumerate(widths) for _ in range(w)]
    if rng.random() < .05:
        rng.shuffle(index)
    names = [variant() for _ in index]
    c = {}
    fill = lambda make, n: ','.join(make() for _ in range(max(1, n + (rng.random() < .06) * rng.choice([-1, 1]))))
    if keep():
        c['filament_self_index'] = ','.join(map(str, index))
    if keep():
        c['filament_extruder_variant'] = ';'.join(f'"{n}"' for n in names)
    if keep():
        c['filament_colour'] = ';'.join(f'#{rng.randrange(1 << 24):06X}' for _ in range(slots))
    c['filament_diameter'] = fill(lambda: '1.75', slots)
    c['filament_type'] = ';'.join(rng.choice(['PLA', 'PETG', 'PA-CF']) for _ in range(slots))
    if keep():
        c['filament_map'] = fill(lambda: str(rng.randrange(0 if rng.random() < .05 else 1, extruders + 1 + (rng.random() < .05))), slots)
    if keep():
        c['filament_volume_map'] = fill(lambda: str(rng.randrange(4)), slots)
    if keep():
        c['extruder_type'] = ','.join(rng.choice(DRIVES) for _ in range(extruders))
    if keep():
        c['nozzle_volume_type'] = ','.join(rng.choice(VOLUMES) for _ in range(extruders))
    if keep():
        c['nozzle_diameter'] = ','.join('0.4' for _ in range(extruders))
    for k, make in VARIANT.items():
        if keep():
            c[k] = fill(make, len(index))
    for k, make in SLOT.items():
        if keep():
            c[k] = (';' if 'components' in k else ',').join(make() for _ in range(slots))
    machine = [(e + 1, variant()) for e in range(extruders) for _ in range(rng.randrange(1, 3))]
    for prefix in ('print', 'printer'):
        if keep():
            c[prefix + '_extruder_id'] = ','.join(str(e) for e, _ in machine)
        c[prefix + '_extruder_variant'] = ';'.join(f'"{n}"' for _, n in machine)
    for k, make in {**PROCESS_VARIANT, **PRINTER}.items():
        if keep():
            c[k] = fill(make, len(machine))
    c.update({k: v for k, v in {**PROCESS, **STRUCTURAL}.items() if v is not None and keep()})
    c['wipe_tower_x'], c['wipe_tower_y'] = '12.5,30', '100'

    def suffix(k, p=.7):
        if rng.random() > p:
            return k
        return k + rng.choice(['#' + str(rng.randrange(len(index) + 2)), '#' + str(rng.randrange(3)), '#', '#1x', '#99999999999'][: 5 if rng.random() < .1 else 2])
    material_keys = [*VARIANT, *[k for k in SLOT if 'mixed' not in k]]
    materials = []
    for _ in range(rng.randrange(4)):
        full = rng.random() < .3
        pick = [suffix(k, .5) for k in rng.sample(material_keys, rng.randrange(1, 6))]
        if rng.random() < .1:
            pick.append('filament_is_mixed')
        materials.append({'slot': rng.randrange(slots + (rng.random() < .1)) if keep() else None, 'full': full,
                          'keys': [] if full else pick + pick[:1], 'full_keys': [base for base in material_keys if keep()] if full else []})
    pool = [*PROCESS, *PROCESS_VARIANT, *PRINTER, 'filament_cost', 'inherits', '#3', '']
    words = ['PLA High Speed', 'PLA', 'PLA-CF X', 'Foo PLA', 'TPU  95A', 'Generic PLA @System', 'A @B @C', '@x', 'T \t', '']
    return {'config': c, 'keys': [suffix(k) for k in rng.sample(pool, rng.randrange(8))], 'materials': materials,
            'ids': [e for e, _ in machine], 'variants': [n for _, n in machine][: rng.randrange(1, 9)],
            'names': rng.sample(words, 3) + [suffix('z_hop', 1)]}


TYPES = ['PLA', 'PLA', 'PETG', 'PLA Basic', 'ABS', '']
VENDORS, IDS, SETTINGS = ['Generic', 'Acme', ''], ['GFL99', 'GFG99', 'P123', ''], ['GFSL99', 'GFSG99', '']
NAMES = ['Generic PLA @System', 'Generic PETG @System', 'Acme PLA', 'Acme PLA @X1', 'My PLA', 'My PETG', 'Zed', 'Acme ABS']
color = lambda: f'#{rng.randrange(1 << 24):06X}'
MIXED = {'filament_is_mixed': (',', lambda: rng.choice('0001')), 'filament_mixed_components': (';', lambda: rng.choice(['"1,2"', '"2,3"', '"1,9"', '1', '""'])),
         'filament_mixed_sublayer_ratios': (';', lambda: rng.choice(['"50,50"', '"30,70"', '""'])),
         'filament_mixed_gradient': (',', lambda: rng.choice('01')),
         'filament_mixed_gradient_range': (';', lambda: rng.choice(['"10,90"', '""'])),
         'filament_mixed_gradient_curve': (';', lambda: rng.choice(['"0,0,1,1"', '""']))}


def mixed(n, p):
    return {k: sep.join(make() for _ in range(n)) for k, (sep, make) in MIXED.items() if keep(p)}


def machine_layout(extruders):
    return [(e + 1, v) for e in range(extruders) for v in rng.sample([f'{d} {v}' for d in DRIVES for v in VOLUMES[:2]], rng.randrange(1, 3))]


def filament(name):
    variants = [variant() for _ in range(rng.choice([1, 1, 2, 3]))]
    c = {'filament_type': rng.choice(TYPES), 'filament_vendor': f'"{rng.choice(VENDORS)}"', 'filament_colour': rng.choice(['""', color()]),
         'filament_extruder_variant': ';'.join(f'"{v}"' for v in variants)}
    c['filament_type'] = f'"{c["filament_type"]}"'
    for k, make in VARIANT.items():
        c[k] = ','.join(make() for _ in variants)
    if rng.random() < .2:
        c['compatible_printers'] = rng.choice(['Printer', 'Other'])
    if rng.random() < .1:
        c['compatible_prints'] = 'Elsewhere'
    if rng.random() < .15:
        c['compatible_printers_condition'] = 'nozzle_diameter[0]>0.5'
    return {'name': name, 'config': c, 'alias': rng.choice(['', name.split(' @')[0]]), 'filament_id': rng.choice(IDS),
            'setting_id': rng.choice(SETTINGS), 'visible': rng.random() < .8}


def receiver():
    j = case()
    c = j['config']
    slots = max(1, len(c.get('filament_colour', '#').split(';')))
    if rng.random() < .97:
        c.setdefault('filament_colour', ';'.join(color() for _ in range(slots)))
    c.update(mixed(slots, .9))
    del j['ids'], j['variants'], j['names']
    if rng.random() < .1:
        del c['filament_type']
    nozzles = rng.choice([1, 1, 2, 3, 4])
    layout = machine_layout(nozzles)
    ids, variants = ','.join(str(e) for e, _ in layout), ';'.join(f'"{v}"' for _, v in layout)
    values = lambda keys: {k: ','.join(make() for _ in layout) for k, make in keys.items() if keep(.8)}
    printer = {'nozzle_diameter': ','.join(['0.4'] * nozzles), 'single_extruder_multi_material': rng.choice('01'),
               'printer_extruder_id': ids, 'printer_extruder_variant': variants,
               'extruder_type': ','.join(rng.choice(DRIVES) for _ in range(nozzles)), **values(PRINTER)}
    process = {'print_extruder_id': ids, 'print_extruder_variant': variants, **values(PROCESS_VARIANT)}
    names = rng.sample(NAMES, rng.randrange(1, len(NAMES) + 1))
    own = [rng.choice(names) for _ in range(rng.randrange(1, 6))]
    if rng.random() < .03:
        own[-1] = 'Missing'
    n = len(own)
    project = {'filament_colour': ';'.join(color() for _ in own), 'filament_multi_colour': ';'.join(color() for _ in own),
               'filament_colour_type': ';'.join(rng.choice('012') for _ in own), 'filament_map': ','.join(str(rng.randrange(1, nozzles + 1)) for _ in own),
               'filament_volume_map': ','.join(rng.choice('01') for _ in own), 'filament_nozzle_map': ','.join('0' for _ in own),
               'nozzle_volume_type': ','.join(rng.choice(VOLUMES[:2]) for _ in range(nozzles)), **mixed(n, 1)}
    if rng.random() < .5:
        project['filament_is_mixed'] = ','.join('0' * n)
    filaments = [filament(name) for name in names]
    selected = own[0] if rng.random() < .8 and own[0] != 'Missing' else rng.choice(names)
    # Only an installed filament can be the selected one.
    next(f for f in filaments if f['name'] == selected)['visible'] = True
    for m in j['materials']:
        slot = m['slot'] or 0
        if rng.random() < .03:
            m['slot'] = rng.choice([7, 30, 63, 64, 70])
        if rng.random() < .3:
            m['keys'] = m['keys'] * (rng.random() < .3) + [k for k in MIXED if keep()]
        name = rng.choice([*NAMES, 'Generic ABS @X1', 'Bambu Generic PLA @X1C', 'New PLA @0.4 nozzle', '', ''])
        m.update(type=rng.choice(TYPES), vendor=rng.choice(VENDORS), filament_id=rng.choice(IDS), setting_id=rng.choice(SETTINGS), name=name,
                 required_type=rng.choice(['', '', 'PLA', 'PETG', 'ABS', 'TPU']), publish_type=keep(.9), color=rng.choice(['', color()]), publish_color=keep(.9))
    author = [machine_layout(rng.randrange(1, 4)) if rng.random() < .8 else [] for _ in range(2)]
    author = [[[e for e, _ in a], [v for _, v in a]] for a in author]
    j['keys'] += [k for k in ('machine_start_gcode', 'nozzle_diameter', 'post_process', 'unknown_key') if rng.random() < .1]
    j.update(printer={'name': 'Printer', 'config': printer, 'edits': {'z_hop': ','.join(number() for _ in layout)} if rng.random() < .5 else {}},
             process={'name': 'Process', 'config': process, 'edits': {'layer_height': '0.13'} if rng.random() < .5 else {}},
             filaments=filaments, selected=selected, edits=rng.choice([{}, {'filament_cost': '77'}, {'filament_type': 'PETG'}]),
             slots=own, project=project, printer_layout=author[0], print_layout=author[1], full=False)
    return j


imports = len(sys.argv) > 5 and sys.argv[5] == 'import'
cases = [receiver() if imports else case() for _ in range(count)]
cases[0]['full'] = True
data = ''.join(json.dumps(c) + '\n' for c in cases).encode()
with ThreadPoolExecutor() as pool:
    a, b = pool.map(lambda p: subprocess.run([p], input=data, stdout=subprocess.PIPE, check=True).stdout.splitlines(), (ref, rust))
if len(a) != count + 1 or len(b) != count + 1:
    sys.exit(f'{len(a)} and {len(b)} answers for {count} requests')


def differences(x, y, path=''):
    if isinstance(x, dict) and isinstance(y, dict):
        for k in {**x, **y}:
            yield from differences(x.get(k, 'absent'), y.get(k, 'absent'), f'{path}/{k}')
    elif isinstance(x, list) and isinstance(y, list) and len(x) == len(y):
        for i, pair in enumerate(zip(x, y)):
            yield from differences(*pair, f'{path}/{i}')
    elif x != y:
        yield f'{path}: {json.dumps(x)[:300]} | {json.dumps(y)[:300]}'


if len(sys.argv) > 6:
    with open(sys.argv[6], 'w') as f:
        for request, answer in zip(cases, a):
            f.write(json.dumps([request, json.loads(answer)], separators=(',', ':'), ensure_ascii=False) + '\n')
bad = 0
for i, (x, y) in enumerate(zip(a, b)):
    if found := list(differences(json.loads(x), json.loads(y))):
        bad += 1
        if bad <= 12:
            print(i, *found[:6], sep='\n  ')
if imports:
    answers = [json.loads(x) for x in a[:-1]]
    done = [x for x in answers if 'error' not in x]
    total = lambda k: sum(len(x[k]) for x in done)
    print(f'{count - bad} of {count} imports identical, {count - len(done)} refused, {total("skipped")} skipped keys, '
          f'{total("replacements")} replacements, {total("relocations")} moved mixes')
    sys.exit(bad > 0)
kept = sum(len(json.loads(x)['filtered']) for x in a[:-1])
print(f'{count - bad if bad else count} of {count} requests identical, {kept} published values, key lists {"match" if json.loads(a[-1]) == json.loads(b[-1]) else "differ"}')
sys.exit(bad > 0)
