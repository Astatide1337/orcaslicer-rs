"""Run with the Rust executable, thumb_replay, release resources and a scratch output directory."""
import os
from pathlib import Path
import subprocess
import sys
import zipfile

rust, replay, resources, output = (Path(v).resolve() for v in sys.argv[1:])
official = Path('scripts/reference_slice.sh').resolve()
cube = Path.home()/'.local/share/orcaslicer-rs/reference/tests/data/20mm_cube.obj'
env = {k:v for k,v in os.environ.items() if k not in (
    'DISPLAY', 'WAYLAND_DISPLAY', 'DBUS_SESSION_BUS_ADDRESS', 'ORCA_GUI_THUMBNAILS')}
output.mkdir(exist_ok=True, parents=True)


def command(exe, directory, *args, desktop=False):
    directory.mkdir(exist_ok=True)
    clean = dict(env)
    if exe != official:
        clean.update(HOME=str(directory), XDG_CONFIG_HOME=str(directory))
    if desktop:
        clean['ORCA_GUI_THUMBNAILS'] = '1'
    subprocess.run([exe, *args], env=clean, cwd=directory, check=True)


def pictures(path):
    with zipfile.ZipFile(path) as archive:
        return {n:archive.read(n) for n in archive.namelist() if n.startswith('Metadata/') and n.endswith('.png')}


for item in sorted((resources/'calib/pressure_advance').glob('*.3mf')):
    args = ['--export-3mf', item.name, item]
    command(official, output/'official', *args)
    command(rust, output/'rust', *args)
    source = output/'official'/item.name
    expected = pictures(source)
    actual = pictures(output/'rust'/item.name)
    if not expected or actual != expected:
        sys.exit(f'{item.name}: headless 3MF PNG entries differ')
    print(item.name, len(actual), 'PNG entries identical, including reused images', flush=True)
    subprocess.run([replay, source, output/item.stem], env=env, check=True)

spec = '48x48/PNG,48x48/JPG,48x48/QOI,48x48/COLPIC,48x48/BTT_TFT'
args = ['--arrange','1','--slice','1','--export-3mf','cube.3mf','--layer-change-gcode',
        'G92 E0','--thumbnails',spec,cube]
for exe, name in [(official,'official'),(rust,'rust'),(rust,'desktop')]:
    command(exe, output/name, *args, desktop=name=='desktop')
    archive = output/name/'cube.3mf'
    with zipfile.ZipFile(archive) as z:
        gcode = z.read('Metadata/plate_1.gcode')
    for marker in (b'; thumbnail begin', b'; thumbnail_JPG begin', b'; thumbnail_QOI begin',
                   b';gimage:', b'; bigtree thumbnail end'):
        if (marker in gcode) != (name=='desktop'):
            sys.exit(f'{name}: unexpected result for {marker}')
    if name=='desktop':
        if len(pictures(archive))!=5:
            sys.exit('Missing rendered plates')
    elif pictures(archive):
        sys.exit(f'{name}: unexpected new headless pictures')
    print(name, 'cube thumbnail markers and parts checked')
