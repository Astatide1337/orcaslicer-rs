#!/usr/bin/env python3
"""corpus.py SEED COUNT [JOBS [OPTIONS [FILAMENTS [TOWER [OBJECTS [tree|timelapse|belt|nozzles|bambu|bambu-nozzles|mixed|mixed-bambu|mixed-nozzles|dynamic|exclusion|detour|reach|sequential|bambu-extra|imex[-MODE]]]]]]]: slices random system profiles and models with the official program into e2e/s<seed>_<n>. TOWER: 0, 1, type1 or type2."""
import os, sys; sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')); import limit
import shutil, json, os, random, subprocess, sys, time, glob
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__))); import overrides
from concurrent.futures import ThreadPoolExecutor
seed, count = int(sys.argv[1]), int(sys.argv[2]); jobs = int(sys.argv[3]) if len(sys.argv) > 3 else 6; most = int(sys.argv[4]) if len(sys.argv) > 4 else 0
filaments = int(sys.argv[5]) if len(sys.argv) > 5 else 1; tower = sys.argv[6] if len(sys.argv) > 6 else '0'; objects = int(sys.argv[7]) if len(sys.argv) > 7 else 1
root = os.environ.get('ORCA_ROOT', os.path.expanduser('~/.local/share/orcaslicer-rs')); prof = root + '/reference/resources/profiles'
here = os.environ.get('ORCA_ORACLE_CACHE', os.path.expanduser('~/.cache/orcaslicer-rs')) + '/export'; rng = random.Random(seed); repo = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
models = [m for m in sorted(glob.glob(root + '/reference/tests/data/*.obj'))]
belt = sys.argv[8:] == ['belt']
mode = sys.argv[8] if len(sys.argv) > 8 else ''; mixed = mode.startswith('mixed')
nozzles = mode in ('nozzles', 'bambu-nozzles', 'mixed-nozzles', 'dynamic', 'reach', 'bambu-extra')
bambu = mode in ('bambu', 'bambu-nozzles', 'mixed-bambu', 'mixed-nozzles', 'dynamic', 'reach', 'bambu-extra')
trees = sys.argv[8:] == ['tree']
imex, _, imex_mode = mode.partition('-')
if mode in ('exclusion', 'detour', 'reach', 'sequential', 'bambu-extra') or imex == 'imex':
    models = [m for m in models if os.path.basename(m) in
              ('2x20x10.obj', 'small_dorito.obj', 'pyramid.obj', '20mm_cube.obj')]
if trees:
    models = [m for m in models if os.path.basename(m) in
              ('overhang.obj', 'bridge.obj', 'A_upsidedown.obj', 'V_standing.obj', 'sloping_hole.obj')]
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
if imex == 'imex':
    vendors = ['Vivedino']
    nozzles = True
if bambu: vendors = ['BBL']
if belt: vendors = ['IdeaFormer', 'Printcepts']
cache = {}
CURVE = '0,0.2|0.4,0.8|1,0.3'
def mix(o, count):
    """The last filaments, but not the first two, are mixtures of the others."""
    real = rng.randint(2, max(2, count - 1)); slots = range(real, count); quote = lambda values: ';'.join(f'"{v}"' for v in values)
    parts = [rng.sample(range(1, real + 1), min(real, rng.choice([2, 2, 2, 3]))) for _ in slots]; none = [''] * real
    shares = [rng.choice([[1, 1, 1], [1, 2, 1], [3, 1, 2], [1, 4, 2]])[:len(p)] for p in parts]
    o['filament_is_mixed'] = ','.join('0' if i < real else '1' for i in range(count))
    o['filament_mixed_components'] = quote(none + [','.join(map(str, p)) for p in parts])
    o['filament_mixed_sublayer_ratios'] = quote(none + [','.join(f'{v / sum(s):.4f}' for v in s) for s in shares])
    o['filament_mixed_gradient'] = ','.join(['0'] * real + [rng.choice('011') for _ in slots])
    o['filament_mixed_gradient_range'] = quote(none + [rng.choice(['', '0.10,0.90', '0.9,0.1', '0.2,0.6']) for _ in slots])
    o['filament_mixed_gradient_curve'] = quote(none + [rng.choice(['', '', CURVE]) for _ in slots])
    o['enable_mixed_color_sublayer'] = rng.choice('0111')
    for key in rng.sample(overrides.FILAMENTS, rng.randint(2, len(overrides.FILAMENTS))): o[key] = str(rng.randint(real, count))
    if o.get('wipe_tower_filament', '0') not in map(str, range(real + 1)): o['wipe_tower_filament'] = '0'
def case(n):
    while True:
        v = rng.choice(vendors)
        if v not in cache: cache[v] = [load(v, k) for k in ('machine', 'process', 'filament')]
        ms, ps, fs = cache[v]
        good = lambda items: [k for k, (f, j) in items.items() if j.get('instantiation') == 'true']
        machines = good(ms)
        if imex == 'imex':
            machines = [name for name in machines if get(ms, name, 'is_imex') == '1']
            if imex_mode:
                machines = [name for name in machines if imex_mode in get(ms, name, 'imex_mode_names')]
                if not machines: raise ValueError(f'Unknown IMEX mode {imex_mode}')
            fs = load('OrcaFilamentLibrary', 'filament')
        if not machines: continue
        m = rng.choice(machines)
        if (len(get(ms, m, 'nozzle_diameter') or [1]) > 1) != nozzles: continue
        fit = lambda items: [k for k in good(items) if m in (get(items, k, 'compatible_printers') or [])]
        if belt:
            if get(ms, m, 'belt_printer') != '1': continue
        elif (most or filaments > 1) and get(ms, m, 'belt_printer') == '1': continue
        p, f = fit(ps), fit(fs)
        if imex == 'imex':
            f = ['Generic PLA @System', 'Generic PLA Matte @System']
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
            if mixed: mix(c['options'], filaments)
            # From 1 on, replay.rs can tell from the file what was multiplied.
            c['options']['flush_multiplier'] = rng.choice(['1', '1.5', '2'])
            if nozzles:
                # Each nozzle has a table of its own. The program reads past the end of a shorter list.
                count = len(get(ms, m, 'nozzle_diameter')); size = range(filaments)
                c['options']['flush_volumes_matrix'] = ','.join('0' if i == j else str(rng.choice([80, 150, 280])) for _ in range(count) for i in size for j in size)
                c['options']['flush_multiplier'] = ','.join(rng.choice(['1', '1.5', '2']) for _ in range(count))
                if mode == 'dynamic':
                    c['options'].update(enable_filament_dynamic_map='1', has_filament_switcher=rng.choice('011'), filament_map_mode='Auto For Flush')
                elif rng.random() < .4:
                    c['options']['filament_map_mode'] = 'Manual'
                    c['options']['filament_map'] = ','.join(str(rng.randint(1, count)) for _ in size)
        if objects > 1:
            c['model'] = [rng.choice(models) for _ in range(rng.randint(2, objects))]
            c['options']['print_sequence'] = rng.choice(['by layer', 'by object'])
            if mode == 'dynamic' and c['options']['print_sequence'] == 'by object':
                # The tool heads of these printers leave no room for a second object.
                c['options'].update(extruder_clearance_radius='20', extruder_clearance_height_to_rod='400', extruder_clearance_height_to_lid='400')
            c['options']['print_order'] = rng.choice(['default', 'as_obj_list', 'snake', 'best_of'])
            c['options']['skirt_type'] = rng.choice(['combined', 'perobject'])
        if trees:
            style = ['default', 'tree_slim', 'tree_strong', 'tree_hybrid', 'organic'][n % 5]
            c['options'].update(
                enable_support='1', support_type='tree(manual)' if n % 7 == 6 else 'tree(auto)',
                support_style=style, support_interface_filament=str(rng.randint(1, filaments)),
                raft_layers=rng.choice(['0', '0', '0', '2']), bridge_no_support='0',
                support_base_pattern=rng.choice(['default', 'hollow', 'lightning']) if style != 'organic' else 'default',
                tree_support_branch_angle=rng.choice(['25', '40', '55']),
                tree_support_branch_distance=rng.choice(['2', '4', '6']),
                tree_support_wall_count=rng.choice(['0', '1', '2']),
                tree_support_auto_brim=rng.choice(['0', '1']),
                tree_support_brim_width=rng.choice(['1', '3', '5']))
        if bambu:
            # Many filaments may not print on the cool plate, which is the default.
            c['options'].setdefault('curr_bed_type', rng.choice(['Textured PEI Plate', 'Textured PEI Plate', 'High Temp Plate']))
        if sys.argv[8:] == ['timelapse']:
            c['options'].update(timelapse_type=str(int(n % 3 == 1)), farthest_point_timelapse=str(int(n % 3 == 2)),
                time_lapse_gcode='M117 TL {timelapse_pos_x} {timelapse_pos_y} {has_timelapse_safe_pos} {clear_to_x0} {timelapse_inline_photo} {farthest_point_timelapse_enabled}')
        if belt:
            axis, angle = [('x',45), ('x',-35), ('y',30), ('y',-45), ('none',0), ('z',15), ('x',60)][n % 7]
            c['options'].update(belt_slice_rotation=axis, belt_slice_rotation_angle=str(angle),
                belt_frame_tilt_decouple=str(n % 2), belt_frame_tilt_angle=rng.choice(['30', '45', '55']),
                belt_printer_infinite_y=str(int(n % 3 != 0)), skirt_loops=str(n % 3),
                brim_type=rng.choice(['outer_only', 'leading_edge_only', 'outer_and_inner']) if n % 4 == 1 else 'no_brim',
                leading_brim_length="15" if n % 12 == 1 else "0", extra_brim_width="2" if n % 12 == 5 else "0",
                enable_support=str(int(n % 4 == 2)), support_type=rng.choice(['normal(auto)', 'tree(auto)']),
                raft_layers='2' if n % 17 == 3 else '0')
        if imex == 'imex':
            choices = get(ms, m, 'imex_mode_names')
            c['options'].update(imex_parallel_mode=imex_mode or rng.choice(choices),
                enable_pressure_advance=rng.choice('01'), pressure_advance='0.036')
        if mode == 'bambu-extra':
            # There are no shipping BBL profiles with >2 extruders. Expand
            # a real profile and supply a complete purge matrix per head.
            heads = rng.choice([3, 4])
            diameter = get(ms, m, 'nozzle_diameter')[0]
            c['options'].update(nozzle_diameter=','.join([diameter] * heads),
                extruder_max_nozzle_count=','.join(['1'] * heads),
                flush_multiplier=','.join(['1'] * heads),
                flush_volumes_matrix=','.join('0' if i == j else str(rng.choice([80, 150, 280]))
                    for _ in range(heads) for i in range(filaments) for j in range(filaments)),
                filament_map_mode='Auto For Flush')
        if mode == 'sequential':
            c['options'].update(print_sequence='by object', extruder_clearance_radius='20',
                extruder_clearance_height_to_rod='400', extruder_clearance_height_to_lid='400')
        if mode in ('exclusion', 'detour', 'reach'):
            points = c['bed'] if isinstance(c['bed'], list) else c['bed'].split(',')
            xs, ys = zip(*(map(float, q.split('x')) for q in points))
            x, y = [round((min(a) + max(a)) / 2 + j) for a, j in zip((xs, ys), c['jitter'])]
            if mode == 'reach':
                volume = f'0..{rng.randint(1, 10)};{x-5}x{y-5},{x+5}x{y-5},{x+5}x{y+5},{x-5}x{y+5}'
                pair = [f'"{volume}"', '""']
                c['options'].update(bed_exclude_volume_mode='per_extruder',
                    extruder_bed_exclude_volumes=';'.join(pair[::rng.choice([-1, 1])]),
                    filament_map_mode='Auto For Flush')
            else:
                if mode == 'detour':
                    c['options']['machine_start_gcode'] = f'G90\nG1 X{x-45} Y{y} Z0.4 F3600'
                x -= rng.randint(16, 35)
                c['options']['bed_exclude_volumes'] = f'0..{rng.randint(1, 20)};{x-5}x{y-8},{x}x{y-8},{x}x{y+8},{x-5}x{y+8}'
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
    """The program leaves these settings out of the file, the first one unless a Bambu printer made it."""
    key = 'bed_temperature_formula'; name = c['machine']; ms = load(name[len(prof) + 1:].split('/')[0], 'machine')
    own = json.load(open(name))['name']; out = {key: get(ms, own, key) or 'by_highest_temp', 'prime_volume_mode': 'Default'}
    for k in ('farthest_point_timelapse', 'support_fast_purge_mode', 'deretract_speed_extruder_change', 'flush_multiplier_fast'):
        if (v := get(ms, own, k)) is not None: out[k] = ','.join(v) if isinstance(v, list) else v
    out.update({k: v for k, v in c['options'].items() if k in out or k in ('farthest_point_timelapse', 'enable_filament_dynamic_map', 'has_filament_switcher')})
    if mode == 'bambu-extra':
        # BBL writes the resolved formula in the G-code. An inherited
        # machine default can differ from the value used by the process.
        del out['bed_temperature_formula']
    if imex == 'imex':
        for key in ('is_imex', 'imex_gantry_count', 'imex_tools_per_gantry', 'imex_tool_layout',
                    'imex_nozzle_clearance_x', 'imex_nozzle_clearance_y', 'imex_mode_names',
                    'imex_mode_gcodes', 'imex_mode_active_tools'):
            value = get(ms, own, key)
            if value is not None:
                out[key] = ';'.join(map(json.dumps, value)) if isinstance(value, list) else value
        out['imex_parallel_mode'] = c['options']['imex_parallel_mode']
    # The file has the nozzles after the plan, the settings before it had all filaments in the first one.
    if c['options'].get('enable_filament_dynamic_map') == '1': out['filament_map'] = ','.join('1' for _ in c['filament'].split(';'))
    return '\n'.join(f'{k} = {v}' for k, v in out.items())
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
if __name__ == '__main__':
    t = time.time(); cases = [(n, case(n)) for n in range(count)]
    with ThreadPoolExecutor(jobs) as ex: res = list(ex.map(run, cases))
    print(f'{sum(res)} of {count} sliced in {time.time()-t:.0f}s')
