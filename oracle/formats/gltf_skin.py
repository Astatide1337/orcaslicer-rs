"""Check static import of meshes bound to translated and rotated joints."""
import base64
import json
from pathlib import Path
import struct
import sys
import tempfile

from compare import dump, image
from gltf_modes import write


def bind(path, mode, case):
    write(path, mode, case & 1, case & 2, False)
    doc = json.loads(path.read_text())
    binary = bytearray(base64.b64decode(doc['buffers'][0]['uri'].split(',')[1]))

    def accessor(data, component, kind, count):
        view = len(doc['bufferViews'])
        doc['bufferViews'].append(dict(buffer=0, byteOffset=len(binary), byteLength=len(data)))
        binary.extend(data)
        doc['accessors'].append(dict(bufferView=view, componentType=component, count=count, type=kind))
        return len(doc['accessors']) - 1

    attrs = doc['meshes'][0]['primitives'][0]['attributes']
    fmt, component = ('<4H', 5123) if case & 4 else ('<4B', 5121)
    attrs['JOINTS_0'] = accessor(struct.pack(fmt, 0, 1, 0, 0) * 6, component, 'VEC4', 6)
    attrs['WEIGHTS_0'] = accessor(struct.pack('<4f', .25, .75, 0, 0) * 6, 5126, 'VEC4', 6)
    matrix = struct.pack('<16f', 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, -10, 0, 0, 1)
    matrices = accessor(matrix * 2, 5126, 'MAT4', 2)
    doc['skins'] = [dict(skeleton=1, joints=[1, 2], inverseBindMatrices=matrices)]
    doc['nodes'][0]['skin'] = 0
    doc['nodes'].extend([dict(name='root', translation=[13, 8, 5], children=[2]),
                         dict(name='tip', rotation=[0, 0, 1, 0])])
    doc['scenes'][0]['nodes'].append(1)
    doc['buffers'][0] = dict(byteLength=len(binary),
                             uri='data:application/octet-stream;base64,' + base64.b64encode(binary).decode())
    path.write_text(json.dumps(doc))


def compare(cpp, rust):
    same = 0
    with tempfile.TemporaryDirectory() as folder:
        path = Path(folder) / 'bound.gltf'
        (path.parent / 'sample.png').write_bytes(image(589))
        for mode in (4, 5, 6):
            for case in range(8):
                write(path, mode, case & 1, case & 2, False)
                base = {kind: dump(cpp, path, kind) for kind in ['assimp', 'scene', 'scene-paint']}
                bind(path, mode, case)
                for kind, twin in base.items():
                    a, b = (dump(exe, path, kind) for exe in (cpp, rust))
                    if a.count(b'@f ') == (2 if mode == 4 else 4) and a == b == twin:
                        same += 1
                    else:
                        print(mode, case, kind, a == twin, a[:18], b[:18])
        write(path, 5, True, False, False)
        unbound = dump(cpp, path, 'assimp')
        for reverse, unused in [(False, False), (True, False), (True, True)]:
            bind(path, 5, 1)
            doc = json.loads(path.read_text())
            if unused:
                doc['meshes'].append(json.loads(json.dumps(doc['meshes'][0])))
            attrs = doc['meshes'][-1]['primitives'][0]['attributes']
            attrs['JOINTS_1'] = attrs['JOINTS_0']
            attrs['WEIGHTS_1'] = attrs['WEIGHTS_0']
            if reverse:
                attrs['JOINTS_0'] = attrs.pop('JOINTS_0')
            path.write_text(json.dumps(doc))
            expected = b'@error\n' if reverse and not unused else unbound
            if all(dump(exe, path, 'assimp') == expected for exe in (cpp, rust)):
                same += 1
            else:
                print('reordered joint sets', reverse, unused)
        for which in ['skin', 'joint', 'matrix', 'weight', 'unused_joint', 'unbound', 'out_of_range', 'gap']:
            bind(path, 5, 1)
            doc = json.loads(path.read_text())
            attrs = doc['meshes'][0]['primitives'][0]['attributes']
            if which == 'gap':
                attrs['JOINTS_1'] = attrs.pop('JOINTS_0')
            elif which in ('unbound', 'out_of_range'):
                attrs['WEIGHTS_0'] = 99
                if which == 'unbound':
                    del doc['nodes'][0]['skin']
                else:
                    doc['nodes'][0]['skin'] = 9
            elif which == 'skin':
                doc['nodes'][0]['skin'] = 9
            elif which == 'unused_joint':
                del doc['nodes'][0]['skin']
                doc['skins'][0]['joints'][0] = 9
            elif which == 'joint':
                doc['skins'][0]['joints'][0] = 9
            elif which == 'matrix':
                doc['skins'][0]['inverseBindMatrices'] = 99
            else:
                doc['meshes'][0]['primitives'][0]['attributes']['WEIGHTS_0'] = 99
            path.write_text(json.dumps(doc))
            a, b = (dump(exe, path, 'assimp') for exe in (cpp, rust))
            if which == 'skin' and a == b == unbound and a.count(b'@f ') == 4:
                same += 1
            elif which != 'skin' and a == b == b'@error\n':
                same += 1
            else:
                print(which, a[:24], b[:24])
    print(f'{same} of 83 identical skinned mesh dumps')
    return same == 83


if __name__ == '__main__':
    sys.exit(not compare(*sys.argv[1:]))
