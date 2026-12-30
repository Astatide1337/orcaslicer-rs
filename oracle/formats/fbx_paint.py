"""Compare FBX material samples and painted models, including embedded videos."""
from pathlib import Path
import sys
import tempfile
import random

from compare import dump, image
from scenes import fbx
from materials import make


def compare(cpp, rust, root):
    paths = sorted(Path(root).rglob('*.[fF][bB][xX]'))
    same = 0
    for path in paths:
        for mode in ['scene', 'scene-paint']:
            a, b = (dump(exe, path, mode) for exe in (cpp, rust))
            valid = b'@f ' in a
            if path.name == 'transparentTest.fbx':
                valid = a == b'@error\n'
            elif path.name == 'spider.fbx':
                # paint.hpp emits the clustered palette before assignment fails.
                valid = (a.count(b'@f ') == 1312 if mode == 'scene' else
                         a == b'@colour D3CAC5\n@colour AFA39C\n@colour CCCCCC\n@error\n')
            if a == b and valid:
                same += 1
            else:
                print(path.name, mode, a[:24], b[:24])
    print(f'{same}/{len(paths) * 2} FBX sample and paint dumps matched')
    binary = 0
    with tempfile.TemporaryDirectory() as folder:
        path = Path(folder) / 'paper.fbx'
        for i in range(8):
            path.write_bytes(fbx(random.Random(i), i % 2 == 1, bool(i & 2), embedded=image(i), assigned=i < 4))
            a, b = (dump(exe, path, 'scene') for exe in (cpp, rust))
            gray = a.count(b'@sample 204 204 204\n')
            if a == b and a.count(b'@f ') == 4 and gray == (0 if i < 4 else 4):
                binary += 1
            else:
                print(i, a[:36], b[:36])
        fallback = 0
        for case in ['missing', 'broken', 'negative', 'high', 'legacy', 'factor']:
            make(path, random.Random(7), int(case in ['missing', 'broken']))
            data = path.read_text()
            if case == 'missing':
                (path.parent / 'color.png').unlink()
            elif case == 'broken':
                (path.parent / 'color.png').write_bytes(b'junk')
            elif case in ['negative', 'high']:
                index = -1 if case == 'negative' else 7
                data = data.replace('a: 0\n', f'a: {index}\n')
            elif case == 'legacy':
                data = data.replace('"DiffuseColor"', '"Diffuse"')
            else:
                data = data.replace('P: "DiffuseColor"', 'P: "DiffuseFactor", "Number", "", "A",0.25\n'
                                    '            P: "DiffuseColor"')
            path.write_text(data)
            a, b = (dump(exe, path, 'scene') for exe in (cpp, rust))
            if a == b and a.count(b'@f ') == 4 and a.count(b'@sample ') == 4:
                fallback += 1
            else:
                print(case, a[:32], b[:32])
    print(f'{fallback}/6 material comparisons matched')
    print(f'{binary}/8 binary embedded images matched')
    return same == len(paths) * 2 == 38 and binary == 8 and fallback == 6


if __name__ == '__main__':
    sys.exit(not compare(*sys.argv[1:]))
