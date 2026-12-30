"""Exercise glTF/GLB strip and fan winding, indexed vertex order, and UVs."""
import base64
import json
import struct
import sys
import tempfile
from pathlib import Path

from compare import dump, image


def write(path, mode, indexed, mirrored, lines, edge=None):
    xyz = [(0, 0, 0), (10, 0, 0), (10, 10, 0), (5, 15, 1), (0, 10, 2), (-5, 5, 1)]
    data = b''.join(struct.pack('<3f', *p) for p in xyz)
    data += b''.join(struct.pack('<2f', i / 6, (i * 3 % 7) / 7) for i in range(6))
    data += struct.pack('<6H', 4, 2, 1, 3, 5, {'bad': 8, 'repeat': 5}.get(edge, 0))
    primitive = dict(mode=mode, attributes={'POSITION': 0, 'TEXCOORD_0': 1}, material=0)
    if indexed:
        primitive['indices'] = 2
    primitives = [primitive]
    if lines:
        primitives.insert(0, dict(mode=1, attributes={'POSITION': 0}))
    doc = dict(asset={'version': '2.0'}, scene=0, scenes=[{'nodes': [0]}],
               nodes=[dict(mesh=0, scale=[-1 if mirrored else 1, 2, 1])],
               meshes=[dict(primitives=primitives)], buffers=[dict(byteLength=len(data))],
               bufferViews=[dict(buffer=0, byteOffset=o, byteLength=n) for o, n in [(0, 72), (72, 48), (120, 12)]],
               accessors=[dict(bufferView=i, componentType=t, count=6, type=k) for i, (t, k) in
                          enumerate([(5126, 'VEC3'), (5126, 'VEC2'), (5123, 'SCALAR')])],
               materials=[dict(pbrMetallicRoughness=dict(baseColorTexture=dict(index=0)))],
               textures=[dict(source=0)], images=[dict(uri='sample.png')])
    if edge == 'tail':
        doc['accessors'][2]['count'] = 5
    doc['accessors'][0].update(min=[-5, 0, 0], max=[10, 15, 2])
    if path.suffix == '.glb':
        header = json.dumps(doc).encode()
        header += b' ' * (-len(header) % 4)
        path.write_bytes(struct.pack('<4sIIII', b'glTF', 2, 28 + len(header) + len(data), len(header), 0x4e4f534a)
                         + header + struct.pack('<II', len(data), 0x004e4942) + data)
    else:
        doc['buffers'][0]['uri'] = 'data:application/octet-stream;base64,' + base64.b64encode(data).decode()
        path.write_text(json.dumps(doc))


def compare(cpp, rust):
    same = 0
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        (root / 'sample.png').write_bytes(image(589))
        for mode in (4, 5, 6):
            for case in range(16):
                path = root / ('part.glb' if case & 1 else 'part.gltf')
                write(path, mode, case & 2, case & 4, case & 8)
                for kind in ['assimp', 'scene', 'scene-paint']:
                    a, b = (dump(exe, path, kind) for exe in [cpp, rust])
                    if a.count(b'@f ') == (2 if mode == 4 else 4) and a == b:
                        same += 1
                    else:
                        print('mismatch', mode, case, kind, a[:30], b[:30])
            for edge in ['bad', 'tail', 'repeat']:
                path = root / 'edge.gltf'
                write(path, mode, True, True, False, edge)
                for kind in ['assimp', 'scene', 'scene-paint']:
                    a, b = (dump(exe, path, kind) for exe in [cpp, rust])
                    if edge == 'repeat' and kind == 'scene-paint':
                        # After degenerate removal the sampled palette cannot map to the mesh.
                        valid = a.startswith(b'@colour ') and a.endswith(b'@error\n')
                    else:
                        valid = a.count(b'@f ') == (1 if mode == 4 else 3)
                    if valid and a == b:
                        same += 1
                    else:
                        print('edge mismatch', mode, edge, kind, a[:70], b[:70])
        for mode in range(4):
            path = root / 'mixed.gltf'
            for variant in ['plain', 'indexed', 'short'] if mode == 1 else ['plain', 'indexed']:
                write(path, 4, False, False, True)
                doc = json.loads(path.read_text())
                primitive = doc['meshes'][0]['primitives'][0]
                primitive['mode'] = mode
                if variant != 'plain':
                    primitive['indices'] = 2
                if variant == 'short':
                    doc['accessors'][2]['count'] = 1
                path.write_text(json.dumps(doc))
                a, b = (dump(exe, path, 'assimp') for exe in [cpp, rust])
                valid = a == b'@error\n' if variant == 'short' else a.count(b'@f ') == 2
                if valid and a == b:
                    same += 1
                else:
                    print('mixed mismatch', mode, variant, a[:32], b[:32])
    print(f'{same} of 180 identical glTF primitive dumps')
    return same == 180


if __name__ == '__main__':
    sys.exit(not compare(*sys.argv[1:]))
