"""archives.py CPP SEED COUNT. Compare model imports and cross-read generated archives."""
import random
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path
from compare import dump, ref, rust


def amf(folder, rng, n):
    x, y, z = [rng.randrange(1, 30) for _ in range(3)]
    points = [(0,0,0), (x,0,0), (0,y,0), (0,0,z)]
    vertices = ''.join(f'<vertex><coordinates><x>{a}</x><y>{b}</y><z>{c}</z></coordinates></vertex>' for a,b,c in points)
    faces = ''.join(f'<triangle><v1>{a}</v1><v2>{b}</v2><v3>{c}</v3></triangle>' for a,b,c in [(0,2,1),(0,1,3),(1,2,3),(2,0,3)])
    xml = f'<amf unit="millimeter"><object id="1"><metadata type="name">part</metadata><mesh><vertices>{vertices}</vertices><volume>{faces}</volume></mesh></object></amf>'
    if n % 7 == 5:
        xml = xml[:rng.randrange(len(xml))]
    path = folder / 'part.amf'
    if n % 2:
        with zipfile.ZipFile(path,'w') as archive:
            archive.writestr('part.amf',xml)
    else:
        path.write_text(xml)
    return path


def compare(cpp, seed, count):
    rng = random.Random(seed)
    checks = failures = 0
    def check(label, a, b):
        nonlocal checks, failures
        checks += 1
        if a != b:
            failures += 1
            i = next((j for j,(x,y) in enumerate(zip(a,b)) if x!=y),min(len(a),len(b)))
            print(label,i,a[i:i+60],b[i:i+60])
    with tempfile.TemporaryDirectory() as root:
        folder = Path(root)
        for n in range(count):
            path = folder / 'layers.zip'
            with zipfile.ZipFile(path,'w') as z:
                z.writestr('config.ini',f'layerHeight={0.1+n/1000}\n')
                if n%2:
                    z.writestr('prusaslicer.ini','layer_height = 0.24\n')
                for name in ['0002.png','0001.PNG','Preview.png','notes.txt']:
                    z.writestr(name,bytes([n%256])*12)
            check(f'zipper {n}',dump(cpp,path,'zipper'),dump(rust,path,'zipper'))
            path = amf(folder,rng,n)
            check(f'amf {n}',dump(cpp,path,'amf'),dump(rust,path,'amf'))
            path = folder / 'part.obj'
            scale = [rng.uniform(0.1,2.) for _ in range(3)]
            lines = (ref / 'tests/data/20mm_cube.obj').read_text().splitlines()
            path.write_text('\n'.join('v '+' '.join(str(float(x)*s) for x,s in zip(line.split()[1:],scale))
                                      if line.startswith('v ') else line for line in lines)+'\n')
            archive = folder / 'export.3mf'
            packages = []
            for exe in (cpp,rust):
                archive.unlink(missing_ok=True)
                subprocess.run([exe,'obj',archive,'prusa'],input=f'{path}\n'.encode(),capture_output=True,check=True,timeout=30)
                with zipfile.ZipFile(archive) as z:
                    packages.append({key:z.read(key) for key in z.namelist()})
                check(f'prusa read {n} {exe}',dump(cpp,archive,'prusa'),dump(rust,archive,'prusa'))
            for key in packages[0].keys() | packages[1].keys():
                check(f'prusa {n} {key}', *(p.get(key,b'') for p in packages))
            for ext in ['stl','ascii.stl']:
                target = folder / ('export.'+ext)
                subprocess.run([cpp,'obj',folder/'export'],input=f'{path}\n'.encode(),capture_output=True,check=True,timeout=30)
                if ext == 'stl':
                    buf = bytearray(target.read_bytes())
                    buf[:10] = b'COLOR=\xff\x10\x20\xff'
                    for j in range(132,len(buf),50):
                        buf[j:j+2] = rng.randbytes(2)
                    target.write_bytes(buf)
                check(f'{ext} {n}',dump(cpp,target,'stl'),dump(rust,target,'stl'))
            bits, speed = rng.choice([0,8,12,16]),rng.choice([0,4,10])
            target = folder / 'part.drc'
            outputs = []
            for exe in (cpp,rust):
                target.unlink(missing_ok=True)
                subprocess.run([exe,'obj',target,'drc',str(bits),str(speed)],input=f'{path}\n'.encode(),
                               capture_output=True,check=True,timeout=30)
                outputs.append(target.read_bytes())
                check(f'drc {n} {exe}', dump(cpp,target,'drc'),dump(rust,target,'drc'))
            check(f'encoded {n} {bits} {speed}',*outputs)
            target.write_bytes(outputs[0][:rng.randrange(len(outputs[0]))])
            check(f'damaged drc {n}',dump(cpp,target,'drc'),dump(rust,target,'drc'))
    print(f'{checks-failures} of {checks} identical')
    return bool(failures)


if __name__ == '__main__':
    sys.exit(compare(sys.argv[1],int(sys.argv[2]),int(sys.argv[3])))
