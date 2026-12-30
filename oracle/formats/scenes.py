"""Binary FBX in both offset widths and multi-buffer glTF with material / texture samples."""
from compare import dump, image, rust
import sys, struct, zlib, random, tempfile, json, base64
from pathlib import Path


def fbx(rng, wide, compress, properties=None, embedded=None, assigned=True):
    version = 7500 if wide else 7400
    prefix = b'Kaydara FBX Binary  \0\x1a\0' + struct.pack('<I',version)
    fmt = '<QQQB' if wide else '<IIIB'
    end = bytes(struct.calcsize(fmt))
    def field(value):
        if isinstance(value, bytes):
            return b'R' + struct.pack('<I', len(value)) + value
        if isinstance(value,str):
            b = value.encode()
            return b'S'+struct.pack('<I',len(b))+b
        if isinstance(value,int):
            if value == version: return b"I"+struct.pack("<i",value)
            return b'L'+struct.pack('<q',value)
        if isinstance(value,float):
            return b'D'+struct.pack('<d',value)
        if value[0] == 'enum':
            return b'I' + struct.pack('<i', value[1])
        dtype,values = value
        b = struct.pack('<'+dtype*len(values),*values)
        if compress:
            b = zlib.compress(b)
        return dtype.encode()+struct.pack('<III',len(values),int(compress),len(b))+b
    def encode(start,nodes):
        b = b''
        for name,values,children in nodes:
            props = b''.join(map(field,values))
            pos = start+len(b)+len(end)+len(name)+len(props)
            inner = encode(pos,children) if children else b''
            b += struct.pack(fmt,pos+len(inner),len(values),len(props),len(name))
            b += name.encode()+props+inner
        return b+end
    def model(i,name,kind):
        return ('Model',[i,name+'\x00\x01Model',kind],[
            ('Properties70',[],[('P',['Lcl Translation','Lcl Translation','','A',*(rng.uniform(-5,5) for _ in range(3))],[])] + (properties or {}).get(i, []))])
    x,y,z = (rng.uniform(2,25) for _ in range(3))
    nodes = [
        ('FBXHeaderExtension',[],[('FBXVersion',[version],[])]),
        ('Objects',[],[
            ('Geometry',[1,'Tetra\x00\x01Geometry','Mesh'],[
                ('Vertices',[('d',[0,0,0,x,0,0,0,y,0,0,0,z])],[]),
                ('PolygonVertexIndex',[('i',[0,2,-2,0,1,-4,1,2,-4,2,0,-4])],[])]),
            model(2,'Tetra','Mesh'),model(3,'Parent','Null')]),
        ('Connections',[],[('C',['OO',i,j],[]) for i,j in [(1,2),(2,3),(3,0)]])]
    if embedded is not None:
        objects = nodes[1][2]
        if assigned:
            objects[0][2].extend([
                ('LayerElementMaterial', [('enum', 0)], [
                    ('MappingInformationType', ['AllSame'], []),
                    ('ReferenceInformationType', ['IndexToDirect'], []),
                    ('Materials', [('i', [0])], [])]),
                ('Layer', [('enum', 0)], [('LayerElement', [], [
                    ('Type', ['LayerElementMaterial'], []), ('TypedIndex', [('enum', 0)], [])])])])
        objects.extend([
            ('Material', [4, 'Paper\x00\x01Material', ''], [('Version', [102], [])]),
            ('Texture', [5, 'Paper\x00\x01Texture', ''], [('FileName', ['paper.png'], []),
                                                       ('RelativeFilename', ['paper.png'], [])]),
            ('Video', [6, 'Paper\x00\x01Video', 'Clip'], [('RelativeFilename', ['paper.png'], []),
                                                      ('Content', [embedded], [])])])
        nodes[2][2].extend([('C', ['OO', 4, 2], []), ('C', ['OP', 5, 4, 'DiffuseColor'], []),
                            ('C', ['OO', 6, 5], [])])
    return prefix+encode(len(prefix),nodes)+bytes(160)


def generate(root,rng,n):
    if n%2==0:
        path = root/'part.fbx'
        data = fbx(rng,n%4==0,n%8<4)
    else:
        path = root/'part.gltf'
        xyz = struct.pack('<12f',0,0,0,10,0,0,0,10,0,0,0,10)
        uv = struct.pack('<8f',*(rng.random() for _ in range(8)))
        ids = struct.pack('<12H',0,2,1,0,1,3,1,2,3,2,0,3)
        (root/'mesh data.bin').write_bytes(xyz+uv)
        (root/'indices.bin').write_bytes(ids)
        mat = {'baseColorFactor':[rng.random(),rng.random(),rng.random(),1.]}
        doc = dict(asset={'version':'2.0'},scene=0,scenes=[{'nodes':[0]}],nodes=[{'mesh':0}],
                   meshes=[{'primitives':[{'attributes':{'POSITION':0,'TEXCOORD_0':1},'indices':2,'material':0}]}],
                   materials=[{'pbrMetallicRoughness':mat}],
                   buffers=[{'uri':'mesh%20data.bin' if n%20==19 else 'mesh data.bin','byteLength':80},{'uri':'indices.bin','byteLength':24}],
                   bufferViews=[{'buffer':0,'byteLength':48},{'buffer':0,'byteOffset':48,'byteLength':32},
                                {'buffer':1,'byteLength':24}],
                   accessors=[{'bufferView':0,'count':4,'componentType':5126,'type':'VEC3','min':[0,0,0],'max':[10,10,10]},
                              {'bufferView':1,'count':4,'componentType':5126,'type':'VEC2'},
                              {'bufferView':2,'count':12,'componentType':5123,'type':'SCALAR'}])
        if n%6!=1:
            mat['baseColorTexture']={'index':0}
            doc['textures']=[{'source':0}]
            png=image(n)
            (root/'color.png').write_bytes(png)
            doc['images']=[{'uri':'color.png' if n%6==3 else 'data:image/png;base64,'+base64.b64encode(png).decode()}]
        data=json.dumps(doc).encode()
    if n%10 in (8,9):
        data=data[:rng.randrange(len(data)//2)]
    path.write_bytes(data)
    return path


if __name__=='__main__':
    cpp, seed, count, *mode = sys.argv[1:]
    rng=random.Random(int(seed))
    same=errors=0
    with tempfile.TemporaryDirectory() as folder:
        for n in range(int(count)):
            path=generate(Path(folder),rng,n)
            a,b=(dump(exe,path,'scene-paint' if mode==['paint'] else 'scene') for exe in (cpp,rust))
            if a!=b:
                print(n,a[:85],b[:85])
            same+=a==b
            errors+=a.startswith(b'@error')
    print(f'{same} of {count} identical, {errors} reference errors')
    sys.exit(same!=int(count))
