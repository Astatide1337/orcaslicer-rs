"""Exercise FBX material links, indexed UVs and transformed parents."""
import random
import sys
import tempfile
from pathlib import Path
from compare import dump, image, rust

UV = '''        LayerElementUV: 0 {
            Version: 101
            Name: "UVMap"
            MappingInformationType: "ByPolygonVertex"
            ReferenceInformationType: "IndexToDirect"
            UV: *8 {
                a: 0.1,0.2,0.7,0.8,0.9,0.6,0.4,0.3
            }
            UVIndex: *12 {
                a: 0,2,1,0,1,3,1,2,3,2,0,3
            }
        }
'''
TEXTURE = '''    Texture: 4, "Texture::Picture", "" {
        Type: "TextureVideoClip"
        Version: 202
        FileName: "color.png"
        RelativeFilename: "color.png"
    }
'''
PARENT = '''    Model: 5, "Model::Parent", "Null" {
        Version: 232
        Properties70: {
            P: "Lcl Translation", "Lcl Translation", "", "A",1.25,-2,0.5
            P: "Lcl Scaling", "Lcl Scaling", "", "A",2,1,2
        }
    }
'''


def make(path, rng, i):
    data = Path(__file__).with_name('solid.fbx').read_text()
    data = data.replace('0.2,0.5,0.8', ','.join(str(rng.random()) for _ in range(3)))
    data = data.replace('}\nConnections:', PARENT + '}\nConnections:')
    data = data.replace('    C: "OO",2,0','    C: "OO",2,5\n    C: "OO",5,0')
    if i % 4 >= 2:
        data = data.replace('"AllSame"','"ByPolygon"').replace('Materials: *1 {\n                a: 0','Materials: *4 {\n                a: 1,0,0,1')
        mat = data[data.index('    Material: 3'):data.index('    Model: 5')]
        mat = mat.replace('Material: 3','Material: 6').replace('Material::Solid','Material::Other')
        start = mat.index('"A",')+4
        mat = mat[:start]+'0.88,0.4,0.5'+mat[mat.index('\n',start):]
        data = data.replace('    Model: 5',mat+'    Model: 5').replace('    C: "OO",3,2','    C: "OO",3,2\n    C: "OO",6,2')
    if i % 2:
        (path.parent/'color.png').write_bytes(image(i))
        data = data.replace('        Layer: 0',UV + '        Layer: 0')
        data = data.replace('            LayerElement: {','''            LayerElement: {
                Type: "LayerElementUV"
                TypedIndex: 0
            }
            LayerElement: {''')
        data = data.replace('}\nConnections:',TEXTURE + '}\nConnections:')
        data = data.replace('Connections: {','Connections: {\n    C: "OP",4,3,"DiffuseColor"')
    path.write_text(data)


if __name__ == '__main__':
    cpp, seed, count = sys.argv[1:]
    rng = random.Random(int(seed))
    same = 0
    with tempfile.TemporaryDirectory() as folder:
        for i in range(int(count)):
            path = Path(folder) / 'scene.fbx'
            make(path, rng, i)
            for mode in ['scene', 'scene-paint']:
                a,b = (dump(exe,path,mode) for exe in (cpp,rust))
                assert a.count(b'@f ') == 4
                same += a == b
                if a != b:
                    print(i,mode,a[:76],b[:76])
    print(f'{same} of {2*int(count)} identical')
    sys.exit(same != 2*int(count))
