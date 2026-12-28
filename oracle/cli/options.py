#!/usr/bin/env python3
"""options.py [JOBS] [case ... | seed=N ...]: runs hand-written command lines with both programs and compares exit codes, texts, reports and files."""
import os, sys; sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')); import limit
import glob, os, random, re, shutil, subprocess, sys
from concurrent.futures import ThreadPoolExecutor
from settings import cache, hidden, programs, report
from slice import in_order, lines
reference = os.path.expanduser('~/.local/share/orcaslicer-rs/reference'); vendor = reference + '/resources/profiles/Creality'
machine = vendor + '/machine/Creality Ender-3 V3 SE 0.4 nozzle.json'
process = vendor + '/process/0.20mm Standard @Creality Ender3V3SE 0.4.json'
filament = vendor + '/filament/Hyper PLA @Ender-3 V3 SE-all.json'
data = reference + '/tests/data/'
def boxes(name, zs, dx=0):
    """20 mm boxes in the middle of the bed between the heights `zs`."""
    path = f'{cache}/cli/options/{name}.obj'; os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, 'w') as f:
        for lo, hi in zs:
            for z in (lo, hi): f.writelines(f'v {x+dx} {y} {z}\n' for x, y in ((100, 100), (120, 100), (120, 120), (100, 120)))
        for n in range(len(zs)):
            for q in ((1, 4, 3, 2), (5, 6, 7, 8), (1, 2, 6, 5), (2, 3, 7, 6), (3, 4, 8, 7), (4, 1, 5, 8)):
                a, b, c, d = (8 * n + v for v in q); f.write(f'f {a} {b} {c}\nf {a} {c} {d}\n')
    return path
box = boxes('box', [(0, 5)]); gap = boxes('gap', [(0, 5), (9, 12)]); high = boxes('high', [(0, 260)])
settings = ['--load-settings', f'{machine};{process}', '--load-filaments', filament]
slicing = ['--arrange', '0', *settings]; out = ['--outputdir', 'out']
# Without an action the original opens its window, so every case here has one.
other = boxes('other', [(0, 3)], 65)
stats = [*slicing, *out, '--export-statistics', '--slice', '0']
cases = {
    'mesh': ['--inspect-mesh', box], 'mesh_two': ['--inspect-mesh', box, gap],
    'mesh_scaled': ['--inspect-mesh', '--scale', '1.5', box], 'mesh_cube': ['--inspect-mesh', data + '20mm_cube.obj'],
    'mesh_rotated': ['--inspect-mesh', '--rotate', '30', box], 'mesh_decimal': ['--inspect-mesh', data + 'overhang.obj'],
    'mesh_slope': ['--inspect-mesh', '--arrange', '0', data + 'V.obj'], 'mesh_hull': ['--inspect-mesh', '--arrange', '0', data + 'extruder_idler.obj'],
    'paint': ['--inspect-paint', box], 'paint_assembly': ['--inspect-paint', '--assemble', box, other],
    'paint_missing': ['--inspect-paint'], 'mesh_conflict': ['--inspect-mesh', '--info', box],
    'stats_two': [*stats, box, other], 'stats_assembly': [*stats, '--assemble', box, other],
    'stats_support': [*stats, '--enable-support', '--support-threshold-angle=40', gap, other],
    'stats_brim': [*stats, '--brim-type=outer_only', '--brim-width=3', box],
    'stats_raft': [*stats, '--raft-layers=2', box], 'stats_order': [*stats, '--print-sequence=by object', boxes('left', [(0, 3)], -80), other],
    'help': ['--help'], 'help_fff': ['--help-fff'], 'version': ['--version'], 'unknown': ['--nonsense'], 'unknown_value': ['--nonsense=3', box],
    'missing_value': ['--slice'], 'bad_number': ['--slice', 'x', box], 'missing_model': [*slicing, '--slice', '0', 'none.obj'], 'missing_settings': ['--load-settings', 'none.json', '--slice', '0', box],
    'wrong_type': [*slicing, '--slice', '0', process], 'bad_option_value': [*slicing, '--slice', '0', '--layer-height=abc', box],
    'bad_enum': [*slicing, '--slice', '0', '--seam-position=abc', box], 'out_of_range': [*slicing, *out, '--slice', '0', '--wall-loops=-3', box], 'thick': [*slicing, *out, '--slice', '0', '--layer-height=2', box],
    'slice': [*slicing, *out, '--slice', '0', box], 'slice_1': [*slicing, *out, '--slice', '1', box], 'slice_2': [*slicing, *out, '--slice', '2', box], 'slice_-1': [*slicing, *out, '--slice', '-1', box],
    'no_directory': [*slicing, '--slice', '0', box], 'two': [*slicing, *out, '--slice', '0', box, data + '20mm_cube.obj'], 'gap': [*slicing, *out, '--slice', '0', gap],
    'gap_no_check': [*slicing, *out, '--no-check', '--slice', '0', gap], 'gap_no_check_later': [*slicing, *out, '--slice', '0', '--no-check', gap], 'gap_support': [*slicing, *out, '--slice', '0', '--enable-support', '--support-threshold-angle=40', gap],
    'strict': [*slicing, *out, '--strict', '--slice', '0', gap], 'strict_overhang': [*slicing, *out, '--strict', '--no-check', '--slice', '0', data + 'overhang.obj'], 'high': [*slicing, *out, '--slice', '0', high],
    'triangles': [*slicing, *out, '--mtcpp', '5', '--slice', '0', box], 'triangles_later': [*slicing, *out, '--slice', '0', '--mtcpp', '5', box], 'time': [*slicing, *out, '--mstpp', '100', '--slice', '0', box],
    'statistics': [*slicing, *out, '--export-statistics', '--slice', '0', box], 'info': ['--info', box], 'info_two': ['--info', box, gap], 'scale': [*slicing, *out, '--scale', '1.5', '--slice', '0', box],
    'rotate': [*slicing, *out, '--rotate', '30', '--slice', '0', box], 'rotate_x': [*slicing, *out, '--rotate-x', '30', '--slice', '0', box], 'rotate_y': [*slicing, *out, '--rotate-y', '-50', '--slice', '0', box],
    'floating': [*slicing, *out, '--slice', '0', boxes('floating', [(3, 9)])], 'sunk': [*slicing, *out, '--slice', '0', boxes('sunk', [(-3, 9)])], 'sunk_kept': [*slicing, *out, '--ensure-on-bed=0', '--slice', '0', boxes('sunk2', [(-3, 9)])],
    'repeat': [*slicing, *out, '--repetitions', '2', '--slice', '0', box], 'colour': [*slicing, *out, '--filament-colour', '#112233', '--slice', '0', box], 'bed': [*slicing, *out, '--curr-bed-type', 'Cool Plate', '--slice', '0', box],
    'no_filament': ['--arrange', '0', '--load-settings', f'{machine};{process}', *out, '--slice', '0', box], 'order': ['--slice', '0', *out, box, *slicing], 'equals': ['--slice=0', '--arrange=0', '--outputdir=out', *settings, box],
    'debug': [*slicing, *out, '--debug', '1', '--slice', '0', box], 'empty_model': [*slicing, *out, '--slice', '0', '/dev/null'], 'export_settings': [*slicing, '--export-settings', 'out.json', box],
    'uptodate': [*slicing, *out, '--uptodate', '--slice', '0', box], 'stl': [*slicing, *out, '--export-stl', box],
    'stls': [*slicing, '--export-stls', 'here', box, gap], 'obj': [*slicing, *out, '--export-obj', box], 'obj_here': ['--export-obj', '--arrange', '0', '--scale', '2', 'box.obj'], 'info_open': ['--info', data + 'overhang.obj', data + 'simplification.obj'],
    'info_stl': ['--info', '--arrange', '0', *sorted(glob.glob(reference + '/resources/**/*.stl', recursive=True))[::25]], 'metadata': [*slicing, *out, '--metadata-name', 'a', '--slice', '0', box],
    'old_link': [*slicing, *out, '--slice', '0', box], 'old_folder': [*slicing, *out, '--slice', '0', box], 'locked': [*slicing, *out, '--slice', '0', box], 'old_link_bad': [*slicing, *out, '--slice', '0', gap],
    'folder_named': [*slicing, *out, '--filename-format={input_filename_base}_{plate_number}_{filament_name}_{layer_height}_{plate_name}{model_name}{num_extruders}', '--slice', '0', box, gap],
    'folder_plain': [*slicing, *out, '--filename-format=a.b_{print_time}', '--export-statistics', '--slice', '0', box], 'folder_empty': [*slicing, *out, '--filename-format', '', '--slice', '0', box], 'folder_deep': [*slicing, *out, '--filename-format=new/{total_weight}', '--slice', '0', box],
    'stats_clones': [*settings, *out, '--clone-objects=3,2', '--export-statistics', '--slice', '0', box, other], 'stats_assembled_clones': [*settings, *out, '--assemble', '--clone-objects=2,1', '--export-statistics', '--slice', '0', box, other],
    'inspect_arranged': [*settings, '--inspect-mesh', '--clone-objects=2,30', box, other], 'inspect_turned': [*settings, '--inspect-mesh', '--allow-rotations', '--rotate', '20', data + 'overhang.obj', box],
    'clones_uneven': [*settings, *out, '--clone-objects=2', '--slice', '0', box, other], 'clones_many': [*settings, *out, '--clone-objects=513', '--slice', '0', box], 'ids_uneven': [*settings, *out, '--load-filament-ids=1,1', '--slice', '0', box], 'id_large': [*settings, *out, '--load-filament-ids=2', '--slice', '0', box],
    'settings_nowhere': ['--export-settings', 'none/x.json', *settings, box], 'filament_missing': ['--load-settings', f'{machine};{process}', '--load-filaments', 'none.json', *out, '--slice', '0', box],
    'new_directory': [*slicing, '--outputdir', 'new', '--slice', '0', box], 'new_directories': [*slicing, '--outputdir', 'new/er', '--slice', '0', box], 'directory_is_file': [*slicing, '--outputdir', 'box.obj', '--slice', '0', box],
    'new_data': ['--datadir', 'fresh/nested', '--info', box], 'new_data_bad': ['--datadir', 'box.obj/nested', '--info', box], 'data_is_file': ['--datadir', 'box.obj', '--info', box],
    'stls_file': [*slicing, '--export-stls', 'box.obj', box], 'stls_bad': [*slicing, '--export-stls', 'box.obj/in', box], 'stl_new': [*slicing, '--outputdir', 'a/b', '--export-stl', box], 'obj_new': [*slicing, '--outputdir', 'a/b', '--export-obj', box],
}
# What is in the folder of a case before it runs, beside `out` and `box.obj`.
def old_link(d): open(d + '/keep', 'w').write('keep'); os.symlink('../keep', d + '/out/plate_1.gcode')
def old_folder(d): os.makedirs(d + '/out/plate_1.gcode/full')
def locked(d): os.chmod(d + '/out', 0o500)
before = {'old_link': old_link, **{k: old_folder for k in ('old_folder', 'folder_named', 'folder_plain', 'folder_empty', 'folder_deep')}, 'locked': locked, 'old_link_bad': old_link}
def seeded(seed):
    rng = random.Random(seed)
    for i in range(10):
        file = boxes(f'r{seed}_{i}', [(0, rng.randint(2, 7))], rng.randint(-70, -10))
        extra = rng.choice([[], ['--assemble'], ['--raft-layers=2'], ['--brim-type=outer_only', '--brim-width=3']])
        cases[f'{seed}_mesh_{i}'] = ['--inspect-mesh', '--arrange', '0', file]
        cases[f'{seed}_turned_{i}'] = [*settings, '--inspect-mesh', '--allow-rotations', '--rotate', str(rng.randint(-180, 180)), *(['--rotate-x', str(rng.randint(-90, 90))] if i % 2 else []), file, other]
        cases[f'{seed}_paint_{i}'] = ['--inspect-paint', '--assemble', file, other]
        cases[f'{seed}_stats_{i}'] = [*stats, *extra, file, other]
def run(program, name):
    d = f'{cache}/cli/options/{name}/{program}'
    if os.path.isdir(d + '/out'): os.chmod(d + '/out', 0o700)
    shutil.rmtree(d, ignore_errors=True); os.makedirs(d + '/out'); shutil.copy(box, d + '/box.obj')
    before.get(name, lambda d: None)(d)
    r = subprocess.run([programs[program], *cases[name]], capture_output=True, text=True, timeout=30, cwd=d, env=hidden)
    # Lines of the log of the original, which ours does not have, begin with a date or a thread.
    clean = lambda t: re.sub(r'(?m)^\[0x.*\n', '', re.sub(r'(?m)^\[\d{4}-.*?\] *', '', t)).replace('Error: unable to open display \n', '').replace(d, '')
    files = {os.path.relpath(f, d) for f in glob.glob(d + '/**', recursive=True) if os.path.isfile(f) and not f.endswith('.log')}
    return {'exit': r.returncode, 'out': clean(r.stdout), 'err': clean(r.stderr), 'files': sorted(files), 'report': in_order(report(d + '/out/result.json')),
        'text': {f: [l for l in lines(d + '/' + f)] for f in files if not f.endswith('result.json')}}
def show(v): return repr(v)[:500]
def compare(name):
    try: a, b = run('theirs', name), run('ours', name)
    except subprocess.TimeoutExpired as e: return name, None, [str(e)[:200]]
    bad = [f'{k}: {show(a[k])}\n    {show(b[k])}' for k in ('exit', 'out', 'err', 'files', 'report') if a[k] != b[k]]
    for f in set(a['text']) & set(b['text']):
        x, y = a['text'][f], b['text'][f]
        if x != y: bad.append(f'{f}: {len(x)} / {len(y)} lines, first difference ' + next((show((p, q)) for p, q in zip(x, y) if p != q), 'is the length'))
    return name, a['exit'], bad
if __name__ == '__main__':
    for arg in sys.argv[2:]:
        if arg.startswith('seed='): seeded(int(arg[5:]))
    same = 0; names = [n for n in cases if len(sys.argv) < 3 or n in sys.argv[2:] or 'seed=' + n.split('_')[0] in sys.argv[2:]]
    with ThreadPoolExecutor(int(sys.argv[1]) if len(sys.argv) > 1 else 6) as pool:
        for name, code, bad in pool.map(compare, names):
            same += not bad
            if bad: print(f'{name} (exit {code})', *bad, sep='\n  ')
    print(f'{same} of {len(names)} identical')
