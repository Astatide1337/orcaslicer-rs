#!/usr/bin/env python3
"""user_presets.py [JOBS]: settings that users saved in a data directory, with parents, old names and mistakes, by both programs."""
import os, sys; sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')); import limit
import json, os, shutil, sys
from concurrent.futures import ThreadPoolExecutor
import settings
profiles = os.path.expanduser('~/.local/share/orcaslicer-rs/reference/resources/profiles')
data = settings.cache + '/cli/data'
VENDORS = ('Creality', 'Voron', 'BBL', 'OrcaFilamentLibrary')
def write(path, **values):
    os.makedirs(os.path.dirname(path), exist_ok=True); json.dump(values, open(path, 'w')); return path
def user(kind, file, folder='default', **values):
    return write(f'{data}/user/{folder}/{kind}/{file}.json', **{'from': 'User', 'type': kind, 'version': '2.5.5.0', 'name': file} | values)
def system(vendor, kind, name): return f'{profiles}/{vendor}/{kind}/{name}.json'
shutil.rmtree(settings.cache + '/cli/data', ignore_errors=True); os.makedirs(data + '/system')
for v in VENDORS:
    shutil.copy(f'{profiles}/{v}.json', data + '/system'); shutil.copytree(f'{profiles}/{v}', f'{data}/system/{v}')
K1, P, F = 'Creality K1 (0.4 nozzle)', '0.20mm Standard @Creality K1 (0.4 nozzle)', 'Generic PLA @Creality K1-all'
installed = lambda kind, name: f'{data}/system/Creality/{kind}/{name}.json'
machine, process, filament = (system('Creality', *x) for x in (('machine', K1), ('process', P), ('filament', F)))
cases = {
    'system': (machine, process, filament),
    'installed': (installed('machine', K1), installed('process', P), installed('filament', F)),
    'process': (machine, user('process', 'Mine', inherits=P, wall_loops='5', sparse_infill_density='33%', outer_wall_speed=['77']), filament),
    'machine': (user('machine', 'My K1', inherits=K1, printable_height='200', machine_start_gcode='G28\n; "mine"', retraction_length=['0.7']), process, filament),
    'filament': (machine, process, user('filament', 'My PLA', inherits=F, nozzle_temperature=['231'], filament_flow_ratio=['0.91'])),
    'child': (machine, user('process', 'A child', inherits='Mine', wall_loops='7'), user('filament', 'A child', inherits='My PLA', filament_max_volumetric_speed=['3'])),
    'all': (f'{data}/user/default/machine/My K1.json', f'{data}/user/default/process/Mine.json', f'{data}/user/default/filament/My PLA.json'),
    'nozzles': (user('machine', 'Two', inherits=K1, nozzle_diameter=['0.4', '0.4']), process, filament),
    'orphan': (machine, user('process', 'Orphan', inherits='Nobody'), filament),
    'root': (machine, user('process', 'Root', wall_loops='4', compatible_printers=[K1]), user('filament', 'Root @' + K1, filament_type=['PETG'])),
    'base': (machine, user('process/base', 'Based', type='process', wall_loops='4', compatible_printers=[K1], inherits=''), filament),
    'generic': (machine, process, user('filament', 'Other', inherits='Nobody Generic PETG @Nothing')),
    'other_kind': (machine, user('process', 'Extra', inherits=P, nozzle_temperature=['200'], printable_height='30'), filament),
    'no_version': (machine, user('process', 'Unversioned', inherits=P, version=''), filament),
    'no_type': (machine, user('process', 'Untyped', inherits=P, type=None, wall_loops='6'), filament),
    'renamed': (machine, user('process', 'File name', inherits=P, name='Another name', wall_loops='6'), filament),
    'outside': (machine, write(settings.cache + '/cli/Outside.json', **{'from': 'User', 'type': 'process', 'name': 'Outside', 'inherits': P}), filament),
    'folder': (machine, user('process', 'Someone', folder='someone', inherits=P), filament),
    'different': (machine, user('process', 'Listed', inherits=P, wall_loops='9', different_settings_to_system=['top_shell_layers']), filament),
    'bambu': tuple(system('BBL', *x) for x in (('machine', 'Bambu Lab X1 Carbon 0.4 nozzle'), ('process', '0.20mm Standard @BBL X1C'), ('filament', 'Bambu PLA Basic @BBL X1C'))),
    'voron': tuple(system(v, *x) for v, *x in (('Voron', 'machine', 'Voron 2.4 250 0.4 nozzle'), ('Voron', 'process', '0.20mm Standard @Voron'), ('OrcaFilamentLibrary', 'filament', 'Generic PLA @System'))),
}
# An option without a value is one that the file leaves out.
path = f'{data}/user/default/process/Untyped.json'; j = json.load(open(path)); del j['type']; json.dump(j, open(path, 'w'))
model = data + '/box.obj'
corners = [(x, y, z) for x in (0, 20) for y in (0, 20) for z in (0, 5)]
faces = [(1, 2, 4), (1, 4, 3), (5, 7, 8), (5, 8, 6), (1, 5, 6), (1, 6, 2), (3, 4, 8), (3, 8, 7), (1, 3, 7), (1, 7, 5), (2, 6, 8), (2, 8, 4)]
open(model, 'w').write(''.join('v %g %g %g\n' % c for c in corners) + ''.join('f %d %d %d\n' % f for f in faces))
def case(name):
    m, p, f = cases[name]
    args = ['--datadir', data, '--arrange', '0', '--load-settings', m + ';' + p, '--load-filaments', f, model]
    return settings.compare('user_' + name, args)
if __name__ == '__main__':
    missing = [f for c in cases.values() for f in c if not os.path.exists(f)]
    assert not missing, missing
    settings.main(cases, case, int(sys.argv[1]) if len(sys.argv) > 1 else 6)
