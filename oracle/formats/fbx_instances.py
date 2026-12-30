"""Check shared FBX geometry, material ownership, and world-space copy order."""
from pathlib import Path
import sys
import tempfile

from compare import dump


def scene(path, case):
    data = Path(__file__).with_name('solid.fbx').read_text()
    geometry = data[data.index('    Geometry:'):data.index('    Model:')]
    if case & 32:
        geometry = geometry.replace('"AllSame"', '"ByPolygon"').replace(
            'Materials: *1 {\n                a: 0', 'Materials: *4 {\n                a: 1,0,0,1')
    model = data[data.index('    Model:'):data.index('    Material:')]
    material = data[data.index('    Material:'):data.index('}\nConnections:')]
    objects = [geometry, material, material.replace('Material: 3', 'Material: 4')
               .replace('::Solid', '::Red').replace('0.2,0.5,0.8', '1,0,0')]
    if case & 4:
        objects.append(geometry.replace('Geometry: 1', 'Geometry: 5').replace('::Tetra', '::Other')
                       .replace('10,0,0,0,10', '11,0,0,0,10'))
    links = []
    placements = set()
    for i, x in enumerate([1, 1 if case & 1 else 12, 24, 12 if case & 2 else 24]):
        node = 10 + i
        geo = 5 if i == 2 and case & 4 else 1
        mat = 4 if i and case & 8 else 3
        parent = 10 if i and case & 16 else 0
        offset = f'{x - 1},0,0' if parent else f'{x},2,3'
        objects.append(model.replace('Model: 2', f'Model: {node}').replace('::Tetra', f'::Part{i}')
                       .replace('"A",1,2,3', '"A",' + offset))
        links.extend([(geo, node), (mat, node), (node, parent)])
        if case & 32:
            links.append((7 - mat, node))
        placements.add((geo, x))
    path.write_text(data[:data.index('    Geometry:')] + ''.join(objects) + '}\nConnections: {\n'
                    + ''.join(f'    C: "OO",{i},{j}\n' for i, j in links) + '}\n')
    return 4 * len(placements)


def compare(cpp, rust):
    same = 0
    with tempfile.TemporaryDirectory() as folder:
        path = Path(folder) / 'copies.fbx'
        for case in range(64):
            faces = scene(path, case)
            for mode in ['assimp', 'scene', 'scene-paint']:
                a, b = (dump(exe, path, mode) for exe in (cpp, rust))
                if a == b and a.count(b'@f ') == faces:
                    same += 1
                else:
                    print(case, mode, faces, a.count(b'@f '), b.count(b'@f '), a == b)
    print(f'{same}/192 identical FBX instance dumps')
    return same == 192


if __name__ == '__main__':
    sys.exit(not compare(*sys.argv[1:]))
