#!/usr/bin/env python3
"""foreign.py SCRATCH SEED COUNT: 3MF files as other programs write them, read by the original and by the port (see run.py for the program of the original).

Half of the files name PrusaSlicer, which has a reader of its own."""
import os, sys; sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')); import limit
import random, re, subprocess, sys, zipfile
from pathlib import Path
CPP, RUST = Path.home() / '.cache/orcaslicer-rs/project/main', Path('target/release/examples/project_replay')
CORE, M, P = 'http://schemas.microsoft.com/3dmanufacturing/core/2015/02', 'http://schemas.microsoft.com/3dmanufacturing/material/2015/02', 'http://schemas.microsoft.com/3dmanufacturing/production/2015/06'
UNITS = {'millimeter': 1, 'micron': .001, 'centimeter': 10, 'inch': 25.4, 'foot': 304.8, 'meter': 1000}
def rels(targets): return '<?xml version="1.0"?>\n<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">' + ''.join(f'<Relationship Target="{t}" Id="r{i}" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/>' for i, t in enumerate(targets)) + '</Relationships>'
def transform(rng, unusual=True):
    kind = rng.random(); m = [1, 0, 0, 0, 1, 0, 0, 0, 1]
    if kind < .3: m = [0, 1, 0, -1, 0, 0, 0, 0, 1]
    elif kind < .5: m = [rng.choice([-1, 1]) * rng.uniform(.3, 2) if i % 4 == 0 else 0 for i in range(9)]
    elif kind < .7: m = [round(rng.uniform(-1, 1), 4) for _ in range(9)]
    elif kind < .75 and unusual: m = [1, 0, 0, 0, 1, 0, 0, 0, 0]
    elif kind < .77 and unusual: m = [1, 2, 3, 2, 4, 6, .1, .7, 1]
    text = ' '.join(f'{v:.9g}' for v in m + [round(rng.uniform(0, 200), 3), round(rng.uniform(0, 200), 3), rng.choice([0, 0, rng.uniform(-5, 20)])])
    if unusual and rng.random() < .1: text = rng.choice([' ' + text, text + ' ', text.replace(' ', '  '), text[:-3], text.rsplit(' ', 1)[0], text.replace(' ', '\t'), ''])
    return f' transform="{text}"' if rng.random() < .85 else ''
def box(rng, scale, small=0):
    """A box or a wedge, sometimes inside out, with its middle anywhere."""
    size = [rng.choice([5, 10, 20, 31.7]) for _ in range(3)]; at = [rng.choice([0, 0, 12.5, -30]) for _ in range(3)]
    points = [[(at[k] + size[k] * (i >> k & 1)) / scale for k in range(3)] for i in range(8)]
    if rng.random() < .3: points[4][1] = points[5][1] = points[6][1]
    faces = [(0, 2, 1), (1, 2, 3), (4, 5, 6), (5, 7, 6), (0, 1, 4), (1, 5, 4), (2, 6, 3), (3, 6, 7), (0, 4, 2), (2, 4, 6), (1, 3, 5), (3, 7, 5)]
    if rng.random() < .2: faces = [f[::-1] for f in faces]
    return points, faces
def mesh(rng, unit, prusa):
    points, faces = box(rng, UNITS.get(unit, 1)); broken = rng.random()
    if prusa and rng.random() < .4:
        more = box(rng, UNITS.get(unit, 1)); faces = faces + [tuple(i + 8 for i in f) for f in more[1]]; points = points + more[0]
    if broken < .01: faces = []
    if broken > .995: faces[3] = (0, 1, 99)
    # The original only looks for these where PrusaSlicer did not write the file. The port refuses them everywhere.
    if .99 < broken < .993 and not prusa: points[2][1] = float('nan')
    paints = ['slic3rpe:custom_supports', 'slic3rpe:custom_seam', 'slic3rpe:mmu_segmentation', 'slic3rpe:fuzzy_skin'] if prusa else ['paint_supports', 'paint_seam', 'paint_color', 'paint_fuzzy_skin', 'paint_texture_0', 'slic3rpe:mmu_segmentation', 'pid']
    painted = rng.random() < .3
    def extra(): return f' {rng.choice(paints)}="{rng.choice(["4", "8", "48", "0C", "8444"])}"' if painted and rng.random() < .4 else ''
    return '<mesh><vertices>' + ''.join(f'<vertex x="{x:.9g}" y="{y:.9g}" z="{z:.9g}"/>' for x, y, z in points) + '</vertices><triangles>' + ''.join(f'<triangle v1="{a}" v2="{b}" v3="{c}"{extra()}/>' for a, b, c in faces) + '</triangles></mesh>', len(faces)
def name(rng): return rng.choice(['', '', ' name=""', ' name="Part"', ' name="Teil &amp; &quot;x&quot;"', ' name="Körper 3"', ' name="Object_1"'])
def model(rng, prusa, unit, numbers, others=(), sub=False):
    """The resources of a file and the numbers of its objects with their faces. Groups come after what they group."""
    text, made = '', []
    groups = rng.sample(range(50, 60), rng.choice([0, 0, 1, 3]))
    for g in groups: text += f'<m:colorgroup id="{g}">' + ''.join(f'<m:color color="{rng.choice(["#FF0000", "#00FF00FF", "#0000FF"])}"/>' for _ in range(rng.choice([0, 1, 1, 2]))) + '</m:colorgroup>'
    for number in numbers:
        kind = rng.choice([''] * 6 + [' type="model"'] * 6 + ([' type="other"'] if prusa or rng.random() < .3 else []) + ([' type="support"'] if rng.random() < (.3 if prusa else .05) else []))
        pid = f' pid="{rng.choice(groups + [50])}"' if groups and rng.random() < .8 else ''
        choices = [('', n) for n, _ in made] + list(others)
        if choices and rng.random() < .45:
            inner = '<components>'
            for _ in range(rng.choice([1, 2, 2, 3])):
                path, n = rng.choice(choices); n = n if rng.random() > .02 else 77
                inner += f'<component{f" p:path={chr(34)}{path}{chr(34)}" if path else ""} objectid="{n}"{transform(rng, False)}/>'
            inner += '</components>'; faces = 0
        else: inner, faces = mesh(rng, unit, prusa)
        text += f'<object id="{number}"{kind}{name(rng)}{pid}>{inner}</object>'; made.append((number, faces))
    return f'<resources>{text}</resources>', made
def document(rng, unit, metadata, resources, build):
    head = f'<?xml version="1.0" encoding="UTF-8"?>\n<model{f" unit={chr(34)}{unit}{chr(34)}" if unit else ""} xml:lang="en-US" xmlns="{CORE}" xmlns:m="{M}" xmlns:p="{P}" xmlns:slic3rpe="http://schemas.slic3r.org/3mf/2017/06">\n'
    return head + ''.join(f'<metadata name="{k}">{v}</metadata>\n' for k, v in metadata) + resources + f'<build>{build}</build></model>'
def described(rng, made, prusa):
    """What the file says about objects and their parts."""
    text = '<?xml version="1.0"?>\n<config>'
    for number, faces in made:
        if rng.random() < .3: continue
        said = lambda kind, items: ''.join(f'<metadata{f" type={chr(34)}{kind}{chr(34)}" if prusa else ""} key="{k}" value="{v}"/>' for k, v in items if rng.random() < .5)
        text += f'<object id="{number}" instances_count="1">' + said('object', [('name', 'Named'), ('extruder', rng.choice([0, 1, 2, 5])), ('layer_height' if not prusa else 'fill_density', '0.2')])
        if faces and prusa:
            cuts = [0] + sorted(rng.sample(range(1, faces), rng.choice([0, 0, 1, 2]))) + [faces]
            if faces > 12 and rng.random() < .6: cuts = [0, 12, faces]
            for a, b in zip(cuts, cuts[1:]):
                text += f'<volume firstid="{a}" lastid="{b - 1}">' + said('volume', [('name', 'Volume'), ('modifier', '1'), ('volume_type', rng.choice(['ModelPart', 'ParameterModifier', 'SupportBlocker', 'NegativeVolume'])), ('matrix', '1 0 0 5 0 1 0 6 0 0 1 7 0 0 0 1'), ('source_file', 'a.stl'), ('source_object_id', '3'), ('source_volume_id', '1'), ('source_offset_x', '10.25'), ('extruder', rng.choice([0, 2])), ('perimeters', '3')]) + '<mesh edges_fixed="0" degenerate_facets="0" facets_removed="0" facets_reversed="0" backwards_edges="0"/></volume>'
        elif not prusa:
            for part in rng.sample(range(1, 5), rng.choice([1, 2])):
                text += f'<part id="{part}" subtype="{rng.choice(["normal_part", "modifier_part"])}">' + said('', [('name', 'Volume'), ('matrix', '1 0 0 5 0 1 0 6 0 0 1 7 0 0 0 1'), ('source_offset_x', '10.25'), ('extruder', rng.choice([0, 2])), ('wall_loops', '3')]) + '</part>'
        text += '</object>'
    return text + '</config>'
def case(root, seed, i, prusa=None):
    rng = random.Random(f'foreign {seed} {i}'); prusa = i % 2 == 1 if prusa is None else prusa
    path = root / f'{rng.choice(["part", "Mein Teil", "a.b"])}_{i}.3mf'
    unit = rng.choice(['millimeter'] * 5 + ['', *UNITS]); files = {}; others = []
    main = '3D/3dmodel.model' if prusa else rng.choice(['3D/3dmodel.model'] * 3 + ['3D/other.model'])
    if prusa: metadata = [('Application', 'PrusaSlicer-' + rng.choice(['2.7.1', '2.3.0', '2.8.0-beta1']))] + [('slic3rpe:Version3mf', rng.choice('1112'))] * (rng.random() < .7)
    else: metadata = rng.choice([[], [('Application', 'Ultimaker Cura 5')], [('Application', 'Microsoft 3D Builder'), ('Title', 'x')], [('Title', 'a &amp;amp; b'), ('orca_published', rng.choice('01'))], [('Application', rng.choice(['OrcaSlicer-2.3.0', 'BambuStudio-01.08.00.51']))]])
    if not prusa and rng.random() < .35:
        targets = [f'/3D/Objects/part{k}.model' for k in range(rng.choice([1, 2]))]
        for t in targets:
            # Numbers that two files share are frequent.
            u = rng.choice([unit, 'inch', 'millimeter']); resources, inside = model(rng, prusa, u, rng.sample(range(1, 7), rng.choice([1, 2])), sub=True)
            files[t[1:]] = document(rng, u, [], resources, ''); others += [(t, n) for n, _ in inside]
        if rng.random() < .95: files[main.replace('3D/', '3D/_rels/') + '.rels'] = rels(targets)
    resources, made = model(rng, prusa, unit, rng.sample(range(1, 12), rng.choice([1, 1, 2, 3, 4])), others)
    choices = [('', n) for n, _ in made] + (others if rng.random() < .3 else [])
    items = [rng.choice(choices) for _ in range(rng.choice([1, 1, 2, 3, 5]))]
    if rng.random() < .5: items = [('', n) for n, _ in made] + items
    if rng.random() < .02: items.append(('', 78))
    printable = lambda: rng.choice([''] * 6 + [' printable="1"', ' printable="0"', ' printable="false"'])
    build = ''.join(f'<item objectid="{n}"{f" p:path={chr(34)}{p}{chr(34)}" if p else ""}{transform(rng)}{printable()}/>' for p, n in items)
    if rng.random() < .6 if prusa else rng.random() < .25: files['Metadata/Slic3r_PE_model.config' if prusa else 'Metadata/model_settings.config'] = described(rng, made, prusa)
    if prusa and rng.random() < .5:
        files['Metadata/Slic3r_PE.config'] = '; layer_height = 0.15\n; printer_model = MK4\n'
        files['Metadata/Slic3r_PE_layer_heights_profile.txt'] = 'object_id=1|0;0.2;10;0.2;20;0.3'
    # Both find files however the letters of their names are written.
    other = random.Random(f'letters {seed} {i}'); written = lambda n: other.choice([n.upper(), n.lower(), n.title()]) if other.random() < .1 else n
    with zipfile.ZipFile(path, 'w', zipfile.ZIP_DEFLATED) as z:
        z.writestr('_rels/.rels', rels(['/' + main])); z.writestr(written(main), document(rng, unit, metadata, resources, build))
        for n, data in files.items(): z.writestr(written(n), data)
    return path
def run(exe, paths, mode):
    """The original crashes on some files. They stand alone, and the others are read again without them."""
    r = subprocess.run([exe, mode], input=''.join(f'{p}\n' for p in paths).encode(), capture_output=True)
    if r.returncode < 0 and exe == CPP:
        if len(paths) == 1: return [b'crash']
        half = len(paths) // 2; return run(exe, paths[:half], mode) + run(exe, paths[half:], mode)
    text = b'\n'.join(l for l in r.stdout.splitlines() if l.startswith(b'@')) + b'\n'
    cases = re.split(rb'(?=^@(?:model|error))', text, flags=re.M)[1:]
    assert len(cases) == len(paths), (exe, len(cases), r.stderr[-300:])
    return cases
if __name__ == '__main__':
    root = Path(sys.argv[1]) / f'foreign{sys.argv[2]}'; root.mkdir(parents=True); bad = 0
    paths = [case(root, sys.argv[2], i) for i in range(int(sys.argv[3]))]
    # The command line reads the files of PrusaSlicer like all others.
    for name, paths, mode in (('others', paths[::2], 'bbs'), ('prusa', paths[1::2], 'prusa'), ('prusa, read like others', paths[1::2], 'bbs')):
        a, b = (run(exe, paths, mode) for exe in (CPP, RUST)); different = [(p, x, y) for p, x, y in zip(paths, a, b) if x != y and x != b'crash']; bad += len(different)
        print(name, len(paths) - len(different), '/', len(paths), 'refused', a.count(b'@error\n'), b.count(b'@error\n'), 'crashes of the original', a.count(b'crash'), 'where the port reads the file', sum(x == b'crash' and y != b'@error\n' for x, y in zip(a, b)))
        for p, x, y in different[:6]: print(' ', p.name, next((f'{l.decode()[:90]} / {m.decode()[:90]}' for l, m in zip(x.split(b'\n'), y.split(b'\n')) if l != m), 'length'))
    sys.exit(bool(bad))
