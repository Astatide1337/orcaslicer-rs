"""Exercise glTF scene traversal, repeated meshes and nested transforms."""
import copy
import json
import math
from pathlib import Path
import random
import sys
import tempfile

from compare import dump, image
from gltf_modes import write


def scene(path, case, seed):
    write(path, 5, True, False, False)
    doc = json.loads(path.read_text())
    rng = random.Random(seed)
    doc['meshes'].append(copy.deepcopy(doc['meshes'][0]))
    doc['meshes'][1]['primitives'][0].update(material=1, mode=6)
    doc['materials'].append(dict(pbrMetallicRoughness=dict(baseColorFactor=[0, 1, 0, 1])))
    doc['nodes'] = []
    for i in range(4):
        p = dict(mesh=int(i % 2 == 1 and case & 1 != 0),
                 translation=[i * 20, 1, 2],
                 scale=[-1 if i == 2 else 1, 2, 1])
        if case & 2:
            q = [rng.uniform(-1, 1) for _ in range(4)]
            p['rotation'] = [x / math.hypot(*q) for x in q]
        doc['nodes'].append(p)
    if case & 4:
        doc['nodes'][2] = copy.deepcopy(doc['nodes'][0])
    if case & 16:
        doc['nodes'][3] = copy.deepcopy(doc['nodes'][1])
    if case & 8:
        doc['nodes'][0]['children'] = [1, 2]
        doc['scenes'][0]['nodes'] = [0, 3]
    else:
        doc['scenes'][0]['nodes'] = [0, 1, 2, 3]
    path.write_text(json.dumps(doc))


def compare(cpp, rust):
    same = 0
    with tempfile.TemporaryDirectory() as folder:
        path = Path(folder) / 'part.gltf'
        (path.parent / 'sample.png').write_bytes(image(589))
        for case in range(32):
            for seed in range(3):
                scene(path, case, seed)
                for mode in ('assimp', 'scene', 'scene-paint'):
                    a, b = (dump(exe, path, mode) for exe in (cpp, rust))
                    repeats = 0 if case & 8 else int(bool(case & 4)) + int(bool(case & 16))
                    if a.count(b'@f ') == 4 * (4 - repeats) and a == b:
                        same += 1
                    else:
                        print(case, seed, mode, a.count(b'@f '), b.count(b'@f '))
    print(f'{same} of 288 identical instance dumps')
    return same == 288


if __name__ == '__main__':
    sys.exit(not compare(*sys.argv[1:]))
