"""Compare acceptance, rejection and successful saves with the AppConfig oracle."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile

cases = [
    {'models': [{}]}, {'models': [{'vendor': 'a', 'model': 4, 'nozzle_diameter': '1'}]},
    {'filaments': [True]}, {'presets': {'filaments': ['A', 7]}}, {'presets': {'machine': None}},
    {'presets': {'machine': 'X', 'filament_01': 'B', 'filament': 'A'}},
    {'local_machines': {'a': {'printer_type': 5}}}, {'orca_presets': [{'machine': 22}]},
    {'calis': [{'flow_ratio': '2'}]}, {'calis': [{'presets': [{'nozzle_diameter': 0.4}]}]},
    {'other': {'filament_colors': ['#112233'], 'custom': 'false', 'x': 4}},
    {'other': {'filament_colors': ['#112233', 0]}}, {'print': 5}, {'app': {'filament_presets': 42}},
    {'arbitrary:device': {'name': 'ø', 'enabled': True, 'null': None, 'number': 8, 'extra': [1]}},
    {'models': None, 'orca_presets': None, 'local_machines': None, 'filaments': None},
    {'calis': {'key': {'dev_id': 'A'}}}, {'filaments': 'PLA'},
    {'filaments': {'one': 'B', 'two': 'A'}},
    {'orca_presets': [{'machine': 'Q', 'value': {'color': 'red'}, 'n': 1}]},
]
with tempfile.TemporaryDirectory() as root:
    path = Path(root) / 'OrcaSlicer.conf'
    rejected = 0
    for case in cases + ['{"app":', '{', '{"app": null,}']:
        if isinstance(case, dict):
            case.setdefault('app', {})['slicer_uuid'] = '00112233-4455-4677-8899-000011112222'
            case = json.dumps(case)
        outputs = []
        for program in sys.argv[1:]:
            path.write_text(case)
            result = subprocess.run([program, root, Path(root) / 'dump'], capture_output=True)
            if result.returncode not in (0, 1, 3):
                raise RuntimeError((case, result.returncode, result.stderr))
            if result.returncode and path.read_text() != case:
                raise RuntimeError(('Rejected file changed', case))
            outputs.append(path.read_bytes() if result.returncode == 0 else None)
        if len(outputs) != 2 or outputs[0] != outputs[1]:
            raise RuntimeError((case, [None if s is None else len(s) for s in outputs]))
        rejected += outputs[0] is None
    print(len(cases) + 3, 'matched,', rejected, 'rejected without overwriting')
