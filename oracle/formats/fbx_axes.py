"""FBX SDK line wrapping, global axes and real models from the pinned Assimp tree."""
import itertools
from pathlib import Path
import sys
import tempfile

from compare import dump


def scene(path, axes, mask):
    text = Path(__file__).with_name('solid.fbx').read_text()
    props = ''
    for i, (name, axis) in enumerate(zip(['CoordAxis', 'UpAxis', 'FrontAxis'], axes)):
        sign = -1 if mask & (1 << i) else 1
        props += f'        P: "{name}", "int", "Integer", "",{axis}\n'
        props += f'        P: "{name}Sign", "int", "Integer", "",{sign}\n'
    props += '        P: "UnitScaleFactor", "double", "Number", "",100\n'
    settings = 'GlobalSettings: {\n    Properties70: {\n' + props + '    }\n}\n'
    text = text.replace('Objects: {', settings + 'Objects: {').replace('Version: 232', 'Version: 232\n        Shading: T')
    text = text.replace('10,0,0,0,10', '10,0,\n0,0,10').replace('-2,0,1,-4', '-2,\n0,1,\n-4')
    path.write_text(text)


def compare(cpp, rust, root):
    same = 0
    paths = sorted(Path(root).rglob('*.[fF][bB][xX]'))
    for path in paths:
        a, b = (dump(exe, path, 'assimp') for exe in (cpp, rust))
        if a == b and (a == b'@error\n' if path.name == 'transparentTest.fbx' else b'@f ' in a):
            same += 1
        else:
            print(path.name, a.count(b'@f '), b.count(b'@f '))
    print(f'{same}/{len(paths)} Assimp fixtures matched')
    axis = 0
    with tempfile.TemporaryDirectory() as folder:
        path = Path(folder) / 'axes.fbx'
        for axes in itertools.permutations(range(3)):
            for mask in range(8):
                scene(path, axes, mask)
                for mode in ['assimp', 'scene', 'scene-paint']:
                    a, b = (dump(exe, path, mode) for exe in (cpp, rust))
                    if a == b and a.count(b'@f ') == 4:
                        axis += 1
                    else:
                        print(axes, mask, mode, a[:15], b[:15])
        scene(path, (0, 1, 2), 0)
        first = dump(cpp, path, 'assimp')
        path.write_text(path.read_text().replace('        P: "FrontAxis"',
                        '        P: "UpAxisSign", "int", "Integer", "",-1\n        P: "FrontAxis"'))
        duplicate = first.count(b'@f ') == 4 and all(dump(exe, path, 'assimp') == first for exe in (cpp, rust))
        print('first duplicate axis property retained', duplicate)
    print(f'{axis}/144 FBX axis comparisons matched')
    return same == len(paths) == 19 and axis == 144 and duplicate


if __name__ == '__main__':
    sys.exit(not compare(*sys.argv[1:]))
