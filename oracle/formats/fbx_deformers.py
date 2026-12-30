"""Check that FBX skinning and blend shapes leave static import geometry intact."""
from pathlib import Path
import random
import sys
import tempfile

from compare import dump
from materials import make


def bind(path, case):
    objects = ''
    links = []
    if case & 1:
        objects += '''    Model: 10, "Model::Arm", "LimbNode" {
        Version: 232
        Properties70: {
            P: "Lcl Translation", "Lcl Translation", "", "A",11,22,33
        }
    }
    Deformer: 11, "Deformer::Armature", "Skin" {
        Version: 101
    }
    Deformer: 12, "SubDeformer::Arm", "Cluster" {
        Version: 100
        Indexes: *4 {
            a: 0,1,2,3
        }
        Weights: *4 {
            a: 1,0.25,0.5,1
        }
        Transform: *16 {
            a: 1,0,0,0,0,1,0,0,0,0,1,0,3,2,1,1
        }
        TransformLink: *16 {
            a: 1,0,0,0,0,1,0,0,0,0,1,0,11,22,33,1
        }
    }
'''
        links.extend([(10, 0), (10, 12), (12, 11), (11, 1)])
    if case & 2:
        objects += '''    Deformer: 13, "Deformer::Morph", "BlendShape" {
        Version: 100
    }
    Deformer: 14, "SubDeformer::Tall", "BlendShapeChannel" {
        Version: 100
        DeformPercent: 75
        FullWeights: *1 {
            a: 100
        }
    }
    Geometry: 15, "Geometry::Tall", "Shape" {
        Version: 100
        Indexes: *1 {
            a: 3
        }
        Vertices: *3 {
            a: 2,3,50
        }
        Normals: *3 {
            a: 0,0,1
        }
    }
'''
        links.extend([(15, 14), (14, 13), (13, 1)])
    data = path.read_text().replace('}\nConnections:', objects + '}\nConnections:')
    path.write_text(data.replace('Connections: {\n', 'Connections: {\n'
                                 + ''.join(f'    C: "OO",{a},{b}\n' for a, b in links)))


def compare(cpp, rust):
    rng = random.Random(1392)
    same = 0
    with tempfile.TemporaryDirectory() as folder:
        path = Path(folder) / 'bound.fbx'
        for style in range(4):
            for case in [1, 2, 3]:
                make(path, rng, style)
                base = {m: dump(cpp, path, m) for m in ['assimp', 'scene', 'scene-paint']}
                bind(path, case)
                for mode, expected in base.items():
                    a, b = (dump(exe, path, mode) for exe in (cpp, rust))
                    if a.count(b'@f ') == 4 and a == b == expected:
                        same += 1
                    else:
                        print(style, case, mode, a == expected, a[:18], b[:18])
    print(f'{same}/36 identical static FBX dumps')
    return same == 36


if __name__ == '__main__':
    sys.exit(not compare(*sys.argv[1:]))
