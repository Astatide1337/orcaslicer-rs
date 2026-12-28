#!/usr/bin/env python3
"""export_3mf.py KIND SEED COUNT [JOBS] [N] [WAYS...]: runs the cases of arrange.py (KIND `loose`, or `foreign` with 3MF files of other programs among the models) or project.py (KIND `project`) with `--export-3mf` in both programs and compares every file in the projects that they write. N runs only that case (`all` for all). WAYS are those of project.py, and `pictures` adds pictures, attachments and metadata to the project, `more` a loose file to the command line."""
import os, sys; sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')); import limit
import hashlib, os, random, re, shutil, struct, subprocess, sys, zipfile, zlib
from pathlib import Path
import arrange, project
sys.path.append(os.path.dirname(__file__) + '/../project')
import foreign
from settings import cache, hidden, main, programs, report
from slice import in_labels, in_order, random as has_random
def extra(seed, n):
    """What the command line says besides the case itself."""
    rng = random.Random(f'3mf {seed} {n}'); out = ['--export-3mf', 'x.3mf']
    if rng.random() < .2: out.append('--min-save')
    if rng.random() < .3: out.append('--skip-useless-pick')
    if rng.random() < .3: out += ['--makerlab-name', 'A & "B"', '--makerlab-version', '1<2']
    if rng.random() < .3: out += ['--metadata-name', 'Title;Mine', '--metadata-value', "it's & so;<b>"]
    return out, rng.random() < .3
def png(rng, kind):
    """A picture. Projects only keep those that the original can read as they are."""
    size = rng.choice([(512, 512), (512, 512), (300, 300), (128, 128), (640, 480), (90, 200)]); depth = 3 if kind == 'rgb' else 4
    colours = [bytes(rng.randrange(256) for _ in range(depth)) for _ in range(9)]; step = rng.choice([1, 7, 50])
    rows = b''.join(b'\0' + b''.join(colours[(x // step * y // step + x * x // 90) % 9] for x in range(size[0])) for y in range(size[1]))
    chunk = lambda name, data: struct.pack('>I', len(data)) + name + data + struct.pack('>I', zlib.crc32(name + data))
    data = b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', *size, 8, 2 if depth == 3 else 6, 0, 0, 0)) + chunk(b'IDAT', zlib.compress(rows)) + chunk(b'IEND', b'')
    return data[:len(data) // 2] if kind == 'broken' else data
def decorate(source, target, rng):
    """Copies a project and adds pictures, attachments, presets and metadata."""
    kinds = ['plate', 'plate_no_light', 'top', 'pick']; names = ['thumbnail_file', 'thumbnail_no_light_file', 'top_file', 'pick_file']
    with zipfile.ZipFile(source) as old, zipfile.ZipFile(target, 'w', zipfile.ZIP_DEFLATED) as new:
        plates = old.read('Metadata/model_settings.config').count(b'<plate>'); given = []
        complete = rng.random() < .6
        for i in range(1, plates + 1):
            for kind, name in zip(kinds, names):
                if complete or rng.random() < .7:
                    given.append((i, name, f'Metadata/{kind}_{i}.png'))
                    if complete or rng.random() < .8: new.writestr(f'Metadata/{kind}_{i}.png', png(rng, rng.choice(['rgba'] * 6 + ['rgb', 'broken'])))
        for name in ['notes/read me.txt', '.thumbnails/thumbnail_3mf.png', '.thumbnails/thumbnail_middle.png', '.thumbnails/thumbnail_small.png', 'Model Pictures/a&b.png']:
            if rng.random() < .3: new.writestr('Auxiliaries/' + name, name.encode())
        if rng.random() < .3: new.writestr('Metadata/unknown.txt', b'not for this program')
        for item in old.infolist():
            data = old.read(item)
            if item.filename == 'Metadata/model_settings.config':
                parts = data.decode().split('  </plate>\n')
                for i, name, file in given: parts[i - 1] += f'    <metadata key="{name}" value="{file}"/>\n'
                data = '  </plate>\n'.join(parts).encode()
            if item.filename == '3D/3dmodel.model':
                more = ''.join(f' <metadata name="{k}">{v}</metadata>\n' for k, v in [('Designer', 'A &amp;amp; B'), ('ProfileTitle', 'x &lt; y'), ('Region', 'US'), ('Title', "&amp;quot;It's&quot;"), ('Whatever', '&amp;lt;')] if rng.random() < .4)
                data = re.sub(rb' <metadata name="(Designer|Title)"></metadata>\n', b'', data).replace(b' <resources>', more.encode() + b' <resources>', 1)
            if item.filename == '_rels/.rels' and rng.random() < .4:
                kind = rng.choice(['small', 'middle']); link = f' <Relationship Target="/Auxiliaries/Model Pictures/a&amp;b.png" Id="rel-9" Type="http://schemas.bambulab.com/package/2021/cover-thumbnail-{kind}"/>\n'
                data = data.replace(b'</Relationships>', link.encode() + b'</Relationships>')
            new.writestr(item, data)
def others(seed, n):
    """A case of arrange.py with files of other programs among its models, often in front."""
    rng = random.Random(f'others {seed} {n}'); args = arrange.case(seed, n); d = f'{cache}/cli/foreign/s{seed}_{n}'; shutil.rmtree(d, ignore_errors=True); os.makedirs(d)
    models = [a for a in args if a.endswith('.obj')]; args = args[:len(args) - len(models)]
    first = rng.random() < .8
    if first: args = [a for a in args if rng.random() < .1 or not a.startswith(('--clone-objects', '--load-filament-ids'))]
    given = [str(foreign.case(Path(d), seed, 10 * n + i)) if i == 0 and first or rng.random() < .3 else m for i, m in enumerate(models[:rng.choice([1, 1, 2, 4])])]
    return args + given
def input(kind, seed, n, ways):
    args = plain(kind, seed, n, tuple(w for w in ways if w != 'repeat'))
    if args is None or 'repeat' not in ways: return args
    # Copies need one chosen plate. They go first, which also keeps the case sliced.
    args = list(args)
    for key in ('--slice', '--repetitions'):
        if key in args: i = args.index(key); del args[i:i + 2]
    return ['--slice', '1', '--repetitions', random.Random(f'repeat {seed} {n}').choice('223459')] + args
def plain(kind, seed, n, ways):
    if kind == 'loose': return arrange.case(seed, n)
    if kind == 'foreign': return others(seed, n)
    d, args = project.prepare(seed, n, tuple(w for w in ways if w not in ('pictures', 'more')))
    if not d: return None
    file = d + '/x.3mf'
    if 'pictures' in ways: file = d + '/pictures.3mf'; decorate(d + '/x.3mf', file, random.Random(f'pictures {seed} {n}'))
    rng = random.Random(f'loose {seed} {n}'); more = [rng.choice(arrange.models)] if 'more' in ways else []
    return ['--outputdir', 'out', *args, file, *more]
def case(args, seed, n):
    args = list(args); more, unsliced = extra(seed, n)
    if unsliced and '--slice' in args[1:]:
        i = args.index('--slice')
        # A negative number is an error with or without slicing.
        if int(args[i + 1]) >= 0: del args[i:i + 2]
    return more + args
def files(path):
    try: z = zipfile.ZipFile(path)
    except OSError: return None
    return {i.filename: z.read(i) for i in z.infolist()}
def settings(text):
    """The original writes the objects in the order of their places in memory."""
    parts = re.split(r'(?m)^(?=  <object )|(?<=  </object>\n)', text)
    objects = sorted((p for p in parts if p.startswith('  <object ')), key=lambda p: int(re.search(r'id="(\d+)"', p)[1]))
    return parts[0] + ''.join(objects) + ''.join(p for p in parts[1:] if not p.startswith('  <object '))
class Numbers:
    """Gives the internal numbers of objects and instances the order in which they appear."""
    def __init__(self): self.known = {}
    def __call__(self, m): return m[1] + str(self.known.setdefault(m[2], len(self.known))) + m[3]
def texts(all):
    out, numbers = {}, Numbers(); number_first = sorted(all, key=lambda n: n != 'Metadata/model_settings.config')
    for name in number_first:
        data = all[name]
        if name.endswith('.md5'):
            out[name] = 'right' if data.decode() == hashlib.md5(all[name[:-4]]).hexdigest().upper() else 'wrong'; continue
        try: text = data.decode()
        except UnicodeDecodeError: out[name] = data; continue
        if name.endswith('.gcode'): text = '\n'.join(l for l in text.split('\n') if not l.startswith('; generated by')); text = in_labels(text, lambda v: str(numbers.known.get(v, 'unknown')))
        if name == 'Metadata/model_settings.config': text = re.sub(r'(key="identify_id" value=")(\d+)(")', numbers, settings(text))
        if name == 'Metadata/slice_info.config': text = re.sub(r'(identify_id=")(\d+)(")', numbers, text)
        if re.fullmatch(r'Metadata/plate_\d+\.json', name):
            text = re.sub(r'("id":)(\d+)(,)', Numbers(), text)
            # The original writes whatever was in memory for these two of the prime tower.
            text = re.sub(r'\{"area":[^{}]*?("bbox":[^{}]*?),"layer_height":[^{}]*?(,"name":"wipe_tower")', r'{\1\2', text)
        out[name] = text
    return out
def difference(x, y):
    if type(x) is not type(y) or isinstance(x, bytes): return f'{len(x)} / {len(y)} bytes'
    a, b = x.split('\n'), y.split('\n')
    i = next((i for i, (p, q) in enumerate(zip(a, b)) if p != q), min(len(a), len(b)))
    p, q = (l[i] if i < len(l) else '(end)' for l in (a, b))
    j = max(0, next((j for j, (c, d) in enumerate(zip(p, q)) if c != d), min(len(p), len(q))) - 40)
    return f'{len(a)} / {len(b)} lines, line {i + 1}: {p[j:j + 160]!r} / {q[j:j + 160]!r}'
def run(program, kind, seed, n, args):
    d = f'{cache}/cli/3mf/{kind}{seed}_{n}/{program}'; shutil.rmtree(d, ignore_errors=True); os.makedirs(d + '/out')
    r = subprocess.run([programs[program], *case(args, seed, n)], capture_output=True, text=True, errors='replace', timeout=90, cwd=d, env=hidden)
    open(d + '/log', 'w').write(r.stdout + r.stderr)
    return r.returncode, in_order(report(d + '/out/result.json')) or {}, files(d + '/out/x.3mf')
def compare(kind, seed, n, ways):
    name = f'{kind}{seed}_{n}'
    args = input(kind, seed, n, ways)
    if args is None: return name, 'no project', None
    try: a, b = run('theirs', kind, seed, n, args), run('ours', kind, seed, n, args)
    except subprocess.TimeoutExpired as e: return name, None, ['timeout ' + str(e.cmd[0])]
    if a[0] != b[0]: return name, a[0], [f'exit {a[0]} / {b[0]}']
    bad = [f'{k}: {a[1].get(k)} / {b[1].get(k)}'[:500] for k in sorted({*a[1], *b[1]}) if a[1].get(k) != b[1].get(k)]
    if a[2] is None or b[2] is None: return name, a[0], bad + (['only one project'] if a[2] is not b[2] else [])
    x, y = texts(a[2]), texts(b[2])
    if x.keys() != y.keys(): bad.append(f'only theirs {sorted(x.keys() - y.keys())}, only ours {sorted(y.keys() - x.keys())}')
    unsure = any(n.endswith('.gcode') and has_random(t.split('\n')) for n, t in x.items())
    sliced = re.compile(r'\.gcode|plate_\d+\.(json|statistics)|slice_info|filament_sequence')
    for f in sorted(x.keys() & y.keys()):
        if x[f] != y[f] and not (unsure and sliced.search(f)): bad.append(f'{f}: {difference(x[f], y[f])}')
    return name, a[0], bad or (None if unsure else [])
if __name__ == '__main__':
    kind, seed, count = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
    one = sys.argv[5] if len(sys.argv) > 5 else 'all'
    main(range(count) if one == 'all' else [int(one)], lambda n: compare(kind, seed, n, sys.argv[6:]), int(sys.argv[4]) if len(sys.argv) > 4 else 6)
