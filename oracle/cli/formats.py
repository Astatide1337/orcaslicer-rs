"""formats.py CPP SEED COUNT. Compare direct file loads through slice and 3MF export."""
import random
import subprocess
import sys
import tempfile
from pathlib import Path
from assembly import machine,process,filament,ref
from settings import hidden,main,programs,report
from slice import lines,in_order
from export_3mf import files,texts,difference
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'formats'))
from archives import amf
from scene import scene
from svg import generate
from scenes import generate as external_scene


def compare(cpp,seed,n):
    rng=random.Random(f'formats {seed} {n}')
    with tempfile.TemporaryDirectory() as directory:
        folder=Path(directory)
        if cpp == 'external':
            path = external_scene(folder,rng,n)
        elif cpp == 'svg':
            path = folder / 'shape.svg'
            path.write_text(generate(rng,n,n>=4))
        elif cpp == 'step':
            path = folder / ('part.step' if n%2 else 'part.stp')
            path.write_bytes((ref / 'tests/data' / ['security_classification.step','utf8_part_names.step'][n%2]).read_bytes())
        elif cpp == 'scene':
            path = folder / ['part.glb','part.gltf','part.fbx'][n%3]
            scene(path,rng,n)
        elif n%2:
            path=amf(folder,rng,n//2)
        else:
            path=folder/'part.drc'
            subprocess.run([cpp,'obj',path,'drc',str(rng.choice([0,8,12,16])),str(rng.choice([0,4,10]))],
                           input=f'{ref}/tests/data/20mm_cube.obj\n'.encode(),capture_output=True,check=True,timeout=30)
            if n%8==6:
                path.write_bytes(path.read_bytes()[:rng.randrange(5,30)])
        args=['--load-settings',f'{machine};{process}','--load-filaments',str(filament),
              '--outputdir','out','--slice','0','--export-3mf','x.3mf',str(path)]
        def run(program):
            out=folder/program/'out'
            out.mkdir(parents=True)
            p=subprocess.run([programs[program],*args],capture_output=True,cwd=out.parent,env=hidden,timeout=90)
            archive=files(str(out/'x.3mf'))
            return {'exit':p.returncode,'report':in_order(report(out/'result.json')),
                    'archive':archive is not None,**(texts(archive) if archive else {}),
                    **{p.name:lines(p) for p in out.glob('*.gcode')}}
        a,b=map(run,programs)
        bad=[f'{key}: {difference(str(a.get(key)),str(b.get(key)))}' for key in sorted(a.keys()|b.keys()) if a.get(key)!=b.get(key)]
        return f'formats{seed}_{n}',a['exit'],bad


if __name__=='__main__':
    main(range(int(sys.argv[3])),lambda n:compare(sys.argv[1],int(sys.argv[2]),n),1)
