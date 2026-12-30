"""Compare linked JPEG samples from the same bytes in OBJ, glTF and FBX."""
import json
from pathlib import Path
import random
import sys
import tempfile

from PIL import Image

from compare import dump, sample
from gltf_materials import scene
from materials import make


def compare(cpp, rust, root):
    obj = sample(root, random.Random(19), 2)
    # Give each face its own centroid so a flat-color fallback cannot pass.
    lines = obj.read_text().splitlines()
    original = [line for line in lines if not line.startswith('vt ')]
    coords = [f'vt {i / 13} {((i * 5) % 13) / 13}' for i in range(1, 13)]
    face = 0
    for i, line in enumerate(original):
        if line.startswith('f '):
            face += 1
            original[i] = 'f ' + ' '.join(f"{v.split('/')[0]}/{face}" for v in line.split()[1:])
    obj.write_text('\n'.join(coords + original) + '\n')
    mtl = root / 'colors.mtl'
    mtl.write_text(mtl.read_text().replace('sample.png', 'paint.jpg'))
    gltf = root / 'model.gltf'
    scene(gltf, 'textured')
    doc = json.loads(gltf.read_text())
    doc['images'][0]['uri'] = 'paint.jpg'
    gltf.write_text(json.dumps(doc))
    fbx = root / 'model.fbx'
    make(fbx, random.Random(7), 1)
    fbx.write_text(fbx.read_text().replace('color.png', 'paint.jpg'))
    same = 0
    rng = random.Random(3109)
    for mode in ('RGB', 'L', 'CMYK'):
        for size in [(7, 5), (32, 17)]:
            data = rng.randbytes(size[0] * size[1] * len(mode))
            image = Image.frombytes(mode, size, data)
            for sub in (0, 1, 2):
                for progressive in (False, True):
                    for orientation in [None, *range(1, 9)]:
                        tags = Image.Exif()
                        if orientation:
                            tags[274] = orientation
                        image.save(root / 'paint.jpg', quality=89, subsampling=sub, progressive=progressive, exif=tags)
                        for path, kind in [(obj, 'texture'), (gltf, 'scene'), (fbx, 'scene')]:
                            a, b = (dump(exe, path, kind) for exe in (cpp, rust))
                            samples = [line for line in a.splitlines() if line.startswith(b'@sample ')]
                            if a == b and len(set(samples)) >= 2:
                                same += 1
                            else:
                                print(orientation, mode, size, sub, progressive, path.suffix, a[:40], b[:40], len(set(samples)))
    print(f'{same}/972 JPEG texture dumps matched')
    return same == 972


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as folder:
        sys.exit(not compare(*sys.argv[1:], Path(folder)))
