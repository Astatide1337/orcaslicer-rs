"""Run with taskset -c 0-2 and ulimit -v 8000000. Arguments: scratch directory, seed, count."""
import os, sys; sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')); import limit
import io
import os
import random
import re
import subprocess
import sys
import time
import zipfile
from pathlib import Path

root = Path(sys.argv[1]) / sys.argv[2]
root.mkdir(parents=True)
os.environ["TMPDIR"] = str(root.resolve())
rng = random.Random(int(sys.argv[2]))
cpp = Path.home() / ".cache/orcaslicer-rs/project/main"
rust = Path("target/release/examples/project_replay")
rels = b'''<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
 <Relationship Target="/3D/3dmodel.model" Id="rel-1" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/>
</Relationships>'''


def case(i):
    points = [[rng.randint(-20, 20) for _ in range(3)]]
    for j in range(3):
        p = points[0].copy()
        p[j] += rng.randint(1, 80)
        points.append(p)
    vertices = ''.join(f'<vertex x="{x}" y="{y}" z="{z}"/>' for x, y, z in points)
    paint = rng.choice(['', ' paint_supports="4"', ' paint_seam="8"', ' paint_color="4"', ' paint_fuzzy_skin="4"'])
    faces = ''.join(f'<triangle v1="{a}" v2="{b}" v3="{c}"{paint}/>' for a, b, c in [(0, 2, 1), (0, 1, 3), (1, 2, 3), (2, 0, 3)])
    x, y, z = (rng.uniform(-100, 100) for _ in range(3))
    item = f'<item objectid="1" transform="1 0 0 0 1 0 0 0 1 {x} {y} {z}" printable="{i%2}"/>'
    model = f'<model unit="millimeter"><resources><object id="1" type="model" name="part{i}"><mesh><vertices>{vertices}</vertices><triangles>{faces}</triangles></mesh></object></resources><build>{item}</build></model>'
    if i % 11 == 0:
        model = model.replace('<triangle ', '<triangle face_property="3" paint_texture_6="4" ')
    if i % 20 == 1:
        model = model[:-6]
    if i % 20 == 2:
        model = model.replace('v1="0"', 'v1="4"')
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, 'w', zipfile.ZIP_DEFLATED) as z:
        z.writestr('_rels/.rels', rels)
        z.writestr('3D/3dmodel.model', model)
        if i % 4 == 0:
            kind = ["normal_part", "modifier_part", "negative_part", "support_blocker", "support_enforcer"][(i // 4) % 5]
            z.writestr('Metadata/model_settings.config', f"""<config>
<object id="1" auto_drop="0"><metadata key="name" value="sample{i}"/>
<metadata key="wall_loops" value="4"/><part id="1" subtype="{kind}">
<metadata key="name" value="body"/><metadata key="wall_loops" value="2"/>
</part></object><assemble><assemble_item object_id="1" instance_id="0"
transform="1 0 0 0 1 0 0 0 1 3 4 5" offset="1 2 3"/></assemble></config>""")
        if i % 9 == 0:
            z.writestr('Metadata/custom_gcode_per_layer.xml', """<custom_gcodes_per_layer>
<plate><plate_info id="1"/><layer top_z="1.25" type="4" extruder="1" color="" extra="G4 P50"/>
<mode value="SingleExtruder"/></plate></custom_gcodes_per_layer>""")
        if i % 13 == 0:
            z.writestr('Metadata/cut_information.xml', """<objects><object id="1">
<cut_id id="45" check_sum="1" connectors_cnt="1"/><connectors>
<connector volume_id="0" type="1" r_tolerance="0.3" h_tolerance="0.1"/>
</connectors></object></objects>""")
        if i % 3 == 0:
            z.writestr('Metadata/layer_heights_profile.txt', 'object_id=1|0;0.2;10;0.2\n' if i % 2 else 'object_id=1|0;0.2;10;0.2;20;0.3\n')
        if i % 5 == 0:
            z.writestr('Metadata/brim_ear_points.txt', 'brim_points_format_version=0\nobject_id=1|1 2 3 4\n')
        if i % 7 == 0:
            z.writestr('Metadata/layer_config_ranges.xml', '<objects><object id="1"><range min_z="1" max_z="3"><option opt_key="wall_loops">3</option></range></object></objects>')
    path = root / f'{i}.3mf'
    data = buf.getvalue()
    path.write_bytes(data[:-30] if i % 20 == 0 else data)
    return path


def run(exe, paths, output, mode):
    args = [exe, mode]
    if output:
        output.mkdir(exist_ok=True)
        args.extend([str(output)+'/', "4102" if int(sys.argv[2]) % 2 else "2"])
    start = time.monotonic()
    result = subprocess.run(args, input=''.join(f'{p}\n' for p in paths).encode(), stdout=subprocess.PIPE, stderr=subprocess.PIPE, check=True)
    print(exe.name, len(paths), round(time.monotonic()-start, 3), flush=True)
    lines = b'\n'.join(x for x in result.stdout.splitlines() if x.startswith(b'@'))
    cases = re.split(rb'(?=^@(?:model|error))', lines+b'\n', flags=re.M)[1:]
    assert len(cases) == len(paths), (len(cases), result.stderr[-300:])
    return cases


def compare(paths, outputs, mode="bbs"):
    a, b = (run(exe, paths, out, mode) for exe, out in zip([cpp, rust], outputs))
    diff = [p for p, x, y in zip(paths, a, b) if x != y]
    if any(outputs):
        for path, result in zip(paths, a):
            if result != b"@error\n":
                assert all((out / path.name).is_file() for out in outputs), path
    print("read differences", len(diff), diff[:2], "rejections", a.count(b'@error\n'), b.count(b'@error\n'))
    return len(diff)


def entries(p):
    with zipfile.ZipFile(p) as z:
        return [(info.filename, z.read(info)) for info in z.infolist()]


def prusa_case(i, path):
    with zipfile.ZipFile(path) as z:
        model = z.read("3D/3dmodel.model")
    if i % 2:
        model = model.replace(b"<resources>", b'<metadata name="slic3rpe:Version3mf">1</metadata><resources>')
    dest = root / f"prusa{i}.3mf"
    with zipfile.ZipFile(dest, "w") as z:
        z.writestr("3D/3dmodel.model", model)
    return dest


def amf_case(i):
    points = [(0, 0, 0), (rng.randrange(1, 50), 0, 0), (0, rng.randrange(1, 50), 0), (0, 0, rng.randrange(1, 50))]
    vertices = ''.join(f'<vertex><coordinates><x>{x}</x><y>{y}</y><z>{z}</z></coordinates></vertex>' for x, y, z in points)
    faces = ''.join(f'<triangle><v1>{a}</v1><v2>{b}</v2><v3>{c}</v3></triangle>' for a, b, c in [(0,2,1),(0,1,3),(1,2,3),(2,0,3)])
    instance = f'<constellation id="2"><instance objectid="1"><deltax>{i}</deltax></instance></constellation>' if i % 3 else ''
    if i % 5 == 1:
        instance = instance.replace("</constellation>", '<instance objectid="1"><deltay>8</deltay></instance></constellation>')
    data = f'<amf unit="millimeter"><object id="1"><metadata type="name">o</metadata><mesh><vertices>{vertices}</vertices><volume><metadata type="name">v</metadata>{faces}</volume></mesh></object>{instance}</amf>'
    dest = root / f"input{i}.amf"
    if i % 2:
        with zipfile.ZipFile(dest, 'w') as z:
            z.writestr('input.amf', data)
    else:
        dest.write_text(data)
    return dest


paths = [case(i) for i in range(int(sys.argv[3]))]
outputs = [root / "cpp", root / "rust"]
errors = compare(paths, outputs)
a, b = outputs
names = sorted({p.name for out in outputs for p in out.glob('*.3mf')})
diff = [n for n in names if not (a/n).exists() or not (b/n).exists() or entries(a/n) != entries(b/n)]
print('store differences', len(diff), '/', len(names), diff[:3])
for out in outputs:
    errors += compare(sorted(out.glob('*.3mf')), [None, None])
for mode in ["prusa", "amf"]:
    print(mode)
    valid = [p for i, p in enumerate(paths) if i % 20 > 2][:len(paths)//2]
    samples = [prusa_case(i, p) if mode == "prusa" else amf_case(i) for i, p in enumerate(valid)]
    errors += compare(samples, [None, None], mode)
sys.exit(bool(errors or diff))
