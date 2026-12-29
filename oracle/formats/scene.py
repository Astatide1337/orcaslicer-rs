"""Compare embedded glTF, GLB and ASCII FBX files, including transformed and damaged scenes."""
import base64
import json
import random
import struct
import sys
import tempfile
from pathlib import Path
from compare import dump, rust


def scene(path, rng, n):
    x,y,z = (rng.uniform(1,40) for _ in range(3))
    data = struct.pack('<12f12H',0,0,0,x,0,0,0,y,0,0,0,z,0,2,1,0,1,3,1,2,3,2,0,3)
    node = {'mesh':0,'translation':[rng.uniform(-10,10) for _ in range(3)],
            'scale':[rng.choice([1,2,-1]),1,1]}
    model = dict(asset={'version':'2.0'},scene=0,scenes=[{'nodes':[0]}],nodes=[node],
                 meshes=[{'primitives':[{'attributes':{'POSITION':0},'indices':1}]}],
                 buffers=[{'byteLength':len(data)}],
                 bufferViews=[{'buffer':0,'byteLength':48},{'buffer':0,'byteOffset':48,'byteLength':24}],
                 accessors=[{'bufferView':0,'count':4,'componentType':5126,'type':'VEC3','min':[0,0,0],'max':[x,y,z]},
                            {'bufferView':1,'count':12,'componentType':5123,'type':'SCALAR'}])
    if path.suffix == '.fbx':
        fixture = Path(__file__).resolve().parents[2] / 'crates/project/examples/fixtures/test.fbx'
        mesh = fixture.read_text().replace('0,0,0,10,0,0,0,10,0,0,0,10',f'0,0,0,{x},0,0,0,{y},0,0,0,{z}')
        out = mesh.replace('"A",1,2,3','"A",'+','.join(map(str,node['translation']))).encode()
    elif path.suffix == '.glb':
        header = json.dumps(model).encode()
        header += b' ' * (-len(header)%4)
        out = struct.pack('<4sIIII',b'glTF',2,28+len(header)+len(data),len(header),0x4e4f534a)
        out += header + struct.pack('<II',len(data),0x004e4942) + data
    else:
        model['buffers'][0]['uri'] = 'data:application/octet-stream;base64,'+base64.b64encode(data).decode()
        out = json.dumps(model).encode()
    if n%5 == 4:
        out = out[:rng.randrange(len(out))]
    path.write_bytes(out)


if __name__ == '__main__':
    cpp,seed,count = sys.argv[1:]
    rng = random.Random(int(seed))
    same = 0
    with tempfile.TemporaryDirectory() as folder:
        for n in range(int(count)):
            path = Path(folder) / ['part.glb','part.gltf','part.fbx'][n%3]
            scene(path,rng,n)
            a,b = (dump(exe,path,'assimp') for exe in (cpp,rust))
            if a != b:
                print('mismatch',n,a[:100],b[:100])
            same += a == b
    print(f'{same} of {count} identical')
    sys.exit(same!=int(count))
