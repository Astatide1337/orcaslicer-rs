"""Compare sparse position, UV and index accessors with the pinned Assimp reader."""
import base64
import json
from pathlib import Path
import struct
import sys
import tempfile

from compare import dump, image
from gltf_modes import write


def patch(path, which, width, zero, invalid=False, glb=False):
    doc = json.loads(path.read_text())
    binary = bytearray(base64.b64decode(doc['buffers'][0]['uri'].split(',')[1]))
    accessor = doc['accessors'][which]
    view = doc['bufferViews'][which]
    element = view['byteLength'] // accessor['count']
    changes = [1, 3, 5]
    if zero:
        del accessor['bufferView']
        changes = list(range(1 if which == 0 else 0, 6))

    def append(data):
        binary.extend(bytes(-len(binary) % 4))
        doc['bufferViews'].append(dict(buffer=0, byteOffset=len(binary), byteLength=len(data) + 4))
        binary.extend(bytes(4) + data)
        return dict(bufferView=len(doc['bufferViews']) - 1, byteOffset=4)

    values = bytearray()
    for i in changes:
        start = view['byteOffset'] + i * element
        values.extend(binary[start:start + element])
        binary[start:start + element] = bytes(element)
    if invalid:
        changes[-1] = 6
    indices = append(b''.join(i.to_bytes(width, 'little') for i in changes))
    indices['componentType'] = {1: 5121, 2: 5123, 4: 5125}[width]
    accessor['sparse'] = dict(count=len(changes), indices=indices, values=append(values))
    doc['buffers'][0] = dict(byteLength=len(binary))
    if glb:
        path = path.with_suffix('.glb')
        header = json.dumps(doc).encode()
        header += b' ' * (-len(header) % 4)
        binary.extend(bytes(-len(binary) % 4))
        path.write_bytes(struct.pack('<4sIIII', b'glTF', 2, 28 + len(header) + len(binary), len(header), 0x4e4f534a)
                         + header + struct.pack('<II', len(binary), 0x004e4942) + binary)
    else:
        doc['buffers'][0]['uri'] = 'data:application/octet-stream;base64,' + base64.b64encode(binary).decode()
        path.write_text(json.dumps(doc))


def compare(cpp, rust):
    same = 0
    with tempfile.TemporaryDirectory() as folder:
        path = Path(folder) / 'sparse.gltf'
        (path.parent / 'sample.png').write_bytes(image(589))
        for glb in (False, True):
            target = path.with_suffix('.glb') if glb else path
            write(target, 5, True, False, False)
            dense = {mode: dump(cpp, target, mode) for mode in ['assimp', 'scene', 'scene-paint']}
            for which in range(3):
                for width in [1, 2, 4]:
                    for zero in [False, True]:
                        write(path, 5, True, False, False)
                        patch(path, which, width, zero, glb=glb)
                        for mode, expected in dense.items():
                            a, b = (dump(exe, target, mode) for exe in (cpp, rust))
                            if a.count(b'@f ') == 4 and a == b == expected:
                                same += 1
                            else:
                                print(which, width, zero, mode, a[:20], b[:20])
        write(path, 4, True, False, False)
        patch(path, 0, 2, False, invalid=True)
        if all(dump(exe, path, 'assimp') == b'@error\n' for exe in (cpp, rust)):
            same += 1
    print(f'{same} of 109 identical sparse accessor dumps')
    return same == 109


if __name__ == '__main__':
    sys.exit(not compare(*sys.argv[1:]))
