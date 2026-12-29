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
        count = rng.randint(1, 3)
        item = dict(path=str(obj), count=count, filaments=[1], pos_x=[rng.randrange(10, 40)],
                    pos_y=[30], pos_z=[0], print_params={'wall_loops': str(rng.randint(1, 3))})
        if n % 3 == 1:
            item['assemble_index'] = [1]
        plate = dict(plate_name=f'bed {n}', need_arrange=bool(n % 2), objects=[item])
        if n % 5 == 4:
            item[rng.choice(['filaments', 'count', 'path'])] = rng.choice([[], -1, 'missing'])
        path = folder / 'list.json'
        path.write_text(json.dumps(dict(plates=[plate])))
        args = ['--load-assemble-list', str(path), '--load-settings', f'{machine};{process}',
                '--load-filaments', str(filament), '--outputdir', 'out', '--slice', '0', '--export-3mf', 'x.3mf']

        def run(program):
            out = folder / program / 'out'
            out.mkdir(parents=True)
            result = subprocess.run([programs[program], *args], capture_output=True, env=hidden,
                                    cwd=out.parent, timeout=90)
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
