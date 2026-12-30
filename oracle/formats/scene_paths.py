"""Compare linked Assimp textures, including ambiguous and unavailable files."""
import json
from pathlib import Path
import random
import sys
import tempfile

from compare import dump
from gltf_materials import scene
from materials import make


def compare(cpp, rust, root, suffix):
    root = root / 'Model'
    root.mkdir()
    path = root / ('scene.' + suffix)
    if suffix == 'gltf':
        scene(path, 'textured')
        original = json.loads(path.read_text())
        pixels = root / 'sample.png'

        def write(uri):
            original['images'][0]['uri'] = uri
            path.write_text(json.dumps(original))
    else:
        make(path, random.Random(7), 1)
        original = path.read_text()
        pixels = root / 'color.png'

        def write(uri):
            path.write_text(original.replace('color.png', uri))

    modes = ('scene', 'scene-paint')

    def results(exe):
        return [dump(exe, path, mode) for mode in modes]

    textured = results(cpp)
    write('absent.png')
    solid = results(cpp)
    if any(a == b or b'@f ' not in a or b'@f ' not in b for a, b in zip(textured, solid)):
        raise ValueError(f'{suffix} must distinguish textured and solid material')
    folder = root / 'Paint Folder'
    folder.mkdir()
    image = folder / 'Color %.png'
    pixels.rename(image)
    for name in ['local.png', 'Mixed.png', 'mixed.PNG']:
        (root / name).write_bytes(image.read_bytes())
    cases = [
        ('Paint Folder/Color %.png', textured),
        ('Paint%20Folder/Color%20%25.png', textured),
        ('paint folder/COLOR %.PNG', textured),
        (r'Paint Folder\Color %.png', textured),
        (image.as_uri(), textured),
        (image.as_uri().replace('/Model/', '/model/'), textured),
        ('file://localhost' + image.as_uri()[7:], textured),
        ('removed/local.png', textured),
        ('C:/old/LOCAL.png', textured),
        ('Mixed.png', textured),
        ('MIXED.PNG', solid),
        ('file://remote.invalid/old/local.png', solid),
        ('absent.png', solid),
    ]
    same = 0
    for uri, expected in cases:
        write(uri)
        for mode, a, b, want in zip(modes, results(cpp), results(rust), expected):
            if a == b == want:
                same += 1
            else:
                print(suffix, uri, mode, 'original meets control', a == want, 'same', a == b)
    (root.parent / 'MODEL').mkdir()
    write(image.as_uri().replace('/Model/', '/model/'))
    for mode, a, b, want in zip(modes, results(cpp), results(rust), solid):
        if a == b == want:
            same += 1
        else:
            print(suffix, 'ambiguous root', mode, 'original meets control', a == want, 'same', a == b)
    return same


if __name__ == '__main__':
    count = 0
    for ext in ('gltf', 'fbx'):
        with tempfile.TemporaryDirectory() as folder:
            count += compare(*sys.argv[1:], Path(folder), ext)
    print(f'{count}/56 linked texture dumps matched')
    sys.exit(count != 56)
