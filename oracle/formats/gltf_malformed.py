"""Compare the pinned Assimp type errors, truncated arrays and invalid face indices."""
from pathlib import Path
import sys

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
    return same == len(cases) * 3 == 27


if __name__ == '__main__':
    sys.exit(not compare(*sys.argv[1:]))
