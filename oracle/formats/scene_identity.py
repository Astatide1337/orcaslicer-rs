"""Probe Assimp's identity threshold after world-space instance assignment."""
import json
import math
from pathlib import Path
import sys
import tempfile

from compare import dump, image
from gltf_modes import write
from scenes import fbx


class Coordinates:
    def __init__(self, x, parent):
        self.values = iter((10., 13., 16., x, 0., 0., parent, 0., 0.))

    def uniform(self, lo, hi):
        result = next(self.values)
        assert lo <= result <= hi
        return result


def compare(cpp, rust):
    same = count = 0
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        (root / 'sample.png').write_bytes(image(589))
        for value in [-.01001, -.01, -.00999, 0., .00999, .01, .01001]:
            for case in ['translation', 'scale', 'rotation', 'instances', 'parent', 'fbx', 'fbx-parent']:
                path = root / ('small.fbx' if case.startswith('fbx') else 'small.gltf')
                if case.startswith('fbx'):
                    path.write_bytes(fbx(Coordinates(value, .005 if case == 'fbx-parent' else 0.), False, True))
                else:
                    write(path, 5, True, False, False)
                    doc = json.loads(path.read_text())
                    doc['nodes'] = [dict(mesh=0, translation=[value, 0., 0.])]
                    if case == 'scale':
                        doc['nodes'] = [dict(mesh=0, scale=[1. + value, 1., 1.])]
                    if case == 'rotation':
                        doc['nodes'] = [dict(mesh=0, rotation=[0., 0., math.sin(value / 2), math.cos(value / 2)])]
                    if case == 'instances':
                        doc['nodes'].append(dict(mesh=0))
                        doc['scenes'][0]['nodes'].append(1)
                    if case == 'parent':
                        doc['nodes'].insert(0, dict(children=[1], translation=[.005, 0., 0.]))
                    path.write_text(json.dumps(doc))
                a, b = (dump(exe, path, 'assimp') for exe in (cpp, rust))
                faces = 8 if case == 'instances' and value else 4
                count += 1
                if a == b and a.count(b'@f ') == faces:
                    same += 1
                else:
                    print(case, value, a.count(b'@f '), b.count(b'@f '), a == b)
    print(f'{same}/{count} exact world transform dumps')
    return same == count == 49


if __name__ == '__main__':
    sys.exit(not compare(*sys.argv[1:]))
