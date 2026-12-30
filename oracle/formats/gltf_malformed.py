"""Compare the pinned Assimp type errors, truncated arrays and invalid face indices."""
from pathlib import Path
import sys
import json
import tempfile

from compare import dump


def compare(cpp, rust, folder):
    root = Path(folder)
    cases = [(path, 0) for path in sorted((root / 'wrongTypes').glob('*.gltf'))]
    cases.extend([(root / 'IndexOutOfRange' / 'AllIndicesOutOfRange.gltf', 0),
                  (root / 'IndexOutOfRange' / 'IndexOutOfRange.gltf', 11),
                  (root / 'IncorrectVertexArrays' / 'Cube.gltf', 46)])
    same = 0
    for path, faces in cases:
        for mode in ['assimp', 'scene', 'scene-paint']:
            a, b = (dump(exe, path, mode) for exe in (cpp, rust))
            if path.is_file() and a == b and (a.count(b'@f ') == faces if faces else a == b'@error\n'):
                same += 1
            else:
                print(path.name, mode, a.count(b'@f '), b.count(b'@f '))
    print(f'{same}/{len(cases) * 3} malformed glTF dumps matched')
    bound = 0
    with tempfile.TemporaryDirectory() as temp:
        source = root / 'IncorrectVertexArrays'
        path = Path(temp) / 'Cube.gltf'
        (path.parent / 'Cube.bin').write_bytes((source / 'Cube.bin').read_bytes())
        doc = json.loads((source / path.name).read_text())
        for attr, accessor in [('NORMAL', 2), ('TANGENT', 3), ('TEXCOORD_0', 4), ('COLOR_0', 3), ('_CUSTOM', 2)]:
            doc['meshes'][0]['primitives'][0]['attributes'] = {'POSITION': 1, attr: accessor}
            path.write_text(json.dumps(doc))
            for mode in ['assimp', 'scene', 'scene-paint']:
                a, b = (dump(exe, path, mode) for exe in (cpp, rust))
                if a == b and (a.count(b'@f ') == 46 if attr == '_CUSTOM' else a == b'@error\n'):
                    bound += 1
                else:
                    print(attr, mode, a[:24], b[:24])
    print(f'{bound}/15 attribute binding dumps matched')
    return same == len(cases) * 3 == 27 and bound == 15


if __name__ == '__main__':
    sys.exit(not compare(*sys.argv[1:]))
