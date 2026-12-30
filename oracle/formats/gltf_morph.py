"""Compare default mesh geometry from weighted glTF morph targets."""
import base64
import json
from pathlib import Path
import struct
import sys
import tempfile

from compare import dump, image
from gltf_modes import write


def morph(path, mode, case, invalid=False):
    write(path, mode, case & 1, case & 2, False)
    doc = json.loads(path.read_text())
    binary = bytearray(base64.b64decode(doc['buffers'][0]['uri'].split(',')[1]))
    mesh = doc['meshes'][0]
    primitive = mesh['primitives'][0]
    primitive['targets'] = [{'POSITION': 55 if invalid else 3}]
    mesh['weights'] = [0.75]
    if case & 4:
        doc['nodes'][0]['weights'] = [1.0]
    doc['bufferViews'].append(dict(buffer=0, byteOffset=len(binary), byteLength=72))
    doc['accessors'].append(dict(bufferView=3, componentType=5126, count=6,
                                 type='VEC3', min=[0, 0, 0], max=[0, 0, 50]))
    binary.extend(b''.join(struct.pack('<3f', 0, 0, i * 10) for i in range(6)))
    doc['buffers'][0] = dict(byteLength=len(binary),
                             uri='data:application/octet-stream;base64,' + base64.b64encode(binary).decode())
    path.write_text(json.dumps(doc))


def compare(cpp, rust):
    same = 0
    with tempfile.TemporaryDirectory() as folder:
        path = Path(folder) / 'part.gltf'
        (path.parent / 'sample.png').write_bytes(image(589))
        for mode in (4, 5, 6):
            for case in range(8):
                write(path, mode, case & 1, case & 2, False)
                base = {kind: dump(cpp, path, kind) for kind in ['assimp', 'scene', 'scene-paint']}
                morph(path, mode, case)
                for kind, twin in base.items():
                    a, b = (dump(exe, path, kind) for exe in (cpp, rust))
                    if a.count(b'@f ') == (2 if mode == 4 else 4) and a == b == twin:
                        same += 1
                    else:
                        print(mode, case, kind, a == twin, a[:18], b[:18])
        morph(path, 4, 1)
        doc = json.loads(path.read_text())
        doc['nodes'].append(dict(mesh=0, translation=[25, 0, 0]))
        doc['scenes'][0]['nodes'].append(1)
        path.write_text(json.dumps(doc))
        a, b = (dump(exe, path, 'assimp') for exe in [cpp, rust])
        if a == b and a.count(b'@f ') == 4:
            same += 1
        morph(path, 4, 0, True)
        if all(dump(exe, path, 'assimp') == b'@error\n' for exe in [cpp, rust]):
            same += 1
    print(f'{same} of 74 identical morph target dumps')
    return same == 74


if __name__ == '__main__':
    sys.exit(not compare(*sys.argv[1:]))
