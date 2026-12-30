"""Check glTF integer UV import against Assimp and equivalent float coordinates."""
import base64
import json
from pathlib import Path
import struct
import sys
import tempfile

from compare import dump, image
from gltf_modes import write


def uv_file(path, width, indexed, twin=False):
    source = path.with_suffix('.gltf')
    write(source, 6, indexed, False, False)
    doc = json.loads(source.read_text())
    binary = bytearray(base64.b64decode(doc['buffers'][0]['uri'].split(',')[1]))
    attr = doc['accessors'][1]
    if width == 0:
        if twin:
            del doc['meshes'][0]['primitives'][0]['attributes']['TEXCOORD_0']
        else:
            attr['count'] = 5
    else:
        # Pinned Assimp copies each element into a zeroed aiVector3D.
        values = [struct.pack('<BB', i * 50, 255 - i * 41) if width == 1 else
                  struct.pack('<f', (i + 1) / 8) for i in range(6)]
        if twin:
            values = [v.ljust(8, b'\0') for v in values]
        else:
            attr.update(componentType=5121 if width == 1 else 5123, normalized=True)
        data = b''.join(values)
        binary[72:72 + len(data)] = data
        doc['bufferViews'][1]['byteLength'] = len(data)
        doc['buffers'][0]['uri'] = 'data:application/octet-stream;base64,' + base64.b64encode(binary).decode()
    if path.suffix == '.glb':
        del doc['buffers'][0]['uri']
        header = json.dumps(doc).encode()
        header += b' ' * (-len(header) % 4)
        path.write_bytes(struct.pack('<4sIIII', b'glTF', 2, 28 + len(header) + len(binary), len(header), 0x4e4f534a)
                         + header + struct.pack('<II', len(binary), 0x004e4942) + binary)
    else:
        path.write_text(json.dumps(doc))


def compare(cpp, rust):
    same = 0
    with tempfile.TemporaryDirectory() as folder:
        for path in [Path(folder) / 'uv.gltf', Path(folder) / 'uv.glb']:
            for seed in [14, 99, 589]:
                (path.parent / 'sample.png').write_bytes(image(seed))
                for width in range(3):
                    for indexed in (False, True):
                        uv_file(path, width, indexed, True)
                        expected = {mode: dump(cpp, path, mode) for mode in ['scene', 'scene-paint']}
                        uv_file(path, width, indexed)
                        for mode, twin in expected.items():
                            a, b = (dump(exe, path, mode) for exe in (cpp, rust))
                            samples = [r for r in a.splitlines() if r.startswith(b'@sample ')]
                            if mode == 'scene' and (len(samples) != 4 or (width == 2 and len(set(samples)) == 1)):
                                print('missing texture variation', seed, path, width)
                            elif a.count(b'@f ') == 4 and a == b == twin:
                                same += 1
                            else:
                                print(seed, width, indexed, mode, a == twin, a[-80:], b[-80:])
    print(f'{same} of 72 identical texture coordinate dumps')
    return same == 72


if __name__ == '__main__':
    sys.exit(not compare(*sys.argv[1:]))
