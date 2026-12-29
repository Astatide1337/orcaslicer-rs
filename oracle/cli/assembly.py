#!/usr/bin/env python3
"""assembly.py SEED COUNT [JOBS] compares assembly outputs, including failures."""
import json
import random
import subprocess
import sys
import tempfile
from pathlib import Path
from settings import hidden, main, programs, report
from slice import lines, in_order
from export_3mf import files, texts, difference

ref = Path.home() / '.local/share/orcaslicer-rs/reference'
vendor = ref / 'resources/profiles/Creality'
machine = vendor / 'machine/Creality Ender-3 V3 SE 0.4 nozzle.json'
process = vendor / 'process/0.20mm Standard @Creality Ender3V3SE 0.4.json'
filament = vendor / 'filament/Hyper PLA @Ender-3 V3 SE-all.json'


def compare(seed, n):
    rng = random.Random(f'assembly {seed} {n}')
    with tempfile.TemporaryDirectory() as root:
        folder = Path(root)
        obj = folder / 'part.obj'
        obj.write_text((ref / 'tests/data/20mm_cube.obj').read_text())
        if n % 10 in (5, 6, 7, 8):
            colors = ['1 0 0', '0 1 0', '0 0 1'][:1 + n % 3]
            lines_in = obj.read_text().splitlines()
            if n % 2:
                lines_in = [line + ' ' + rng.choice(colors) if line.startswith('v ') else line for line in lines_in]
            else:
                texture = 'map_Kd sample.png\n' if n % 10 == 8 else ''
                (folder / 'colors.mtl').write_text(''.join(f'newmtl c{i}\nKd {c}\n{texture}' for i,c in enumerate(colors)))
                lines_in = ['mtllib colors.mtl'] + [
                    f'usemtl c{rng.randrange(len(colors))}\n' + line if line.startswith('f ') else line for line in lines_in]
            obj.write_text('\n'.join(lines_in) + '\n')
        count = rng.randint(1, 3)
        item = dict(path=str(obj), count=count, filaments=[1], pos_x=[rng.randrange(10, 40)],
                    pos_y=[30], pos_z=[0], print_params={'wall_loops': str(rng.randint(1, 3))})
        if n % 3 == 1:
            item['assemble_index'] = [1]
        plate = dict(plate_name=f'bed {n}', need_arrange=bool(n % 2), objects=[item])
        if n % 5 == 4:
            item[rng.choice(['filaments', 'count', 'path'])] = rng.choice([[], -1, 'missing'])
        path = folder / 'list.json'
        plates = [plate]
        if n % 10 == 2:
            plates.append(dict(plate_name='extra', need_arrange=True,
                               objects=[dict(item, count=1, pos_x=[0], pos_y=[0])]))
        if n % 10 == 0:
            item['height_ranges'] = [dict(min_z=1, max_z=3, range_params={'layer_height':'0.16','wall_loops':'2'})]
        if n % 10 == 3:
            item['height_ranges'] = [dict(min_z=1, max_z=3, range_params={'wall_loops':'2'})]
        if n % 10 == 1:
            plate['assembled_params'] = [dict(assemble_index=1, print_params={'wall_loops':'4'})]
        path.write_text(json.dumps(dict(plates=plates)))
        args = ['--load-assemble-list', str(path), '--load-settings', f'{machine};{process}',
                '--load-filaments', str(filament), '--outputdir', 'out', '--slice', '0', '--export-3mf', 'x.3mf']

        def run(program):
            out = folder / program / 'out'
            out.mkdir(parents=True)
            result = subprocess.run([programs[program], *args], capture_output=True, env=hidden,
                                    cwd=out.parent, timeout=90)
            if result.returncode in (101, 139): print(program, result.stderr[-1800:], flush=True)
            archive = files(str(out / 'x.3mf'))
            return {'exit': result.returncode, 'report': in_order(report(out / 'result.json')),
                    'archive': archive is not None, **(texts(archive) if archive else {}),
                    **{p.name: lines(p) for p in out.glob('*.gcode')}}

        a, b = map(run, programs)
        bad = []
        for key in sorted(a.keys() | b.keys()):
            if a.get(key) != b.get(key):
                bad.append(f'{key}: {difference(str(a.get(key)), str(b.get(key)))}')
        return f'assembly{seed}_{n}', a['exit'], bad


if __name__ == '__main__':
    main(range(int(sys.argv[2])), lambda n: compare(int(sys.argv[1]), n), int(sys.argv[3]) if len(sys.argv) > 3 else 1)
