"""Exercise glTF material references and the distinction between missing images and broken links."""
import json
from pathlib import Path
import sys
import tempfile

from compare import dump, image
from gltf_modes import write

FALLBACK = ['missing', 'corrupt', 'nested', 'no_source', 'no_index']
INVALID = ['no_images', 'no_materials', 'material_range', 'image_range', 'texture_range', 'sampler_range',
           'no_uri', 'no_view', 'no_mime', 'bad_view']


def scene(path, case):
    write(path, 5, True, False, False)
    doc = json.loads(path.read_text())
    sample = path.parent / 'sample.png'
    sample.write_bytes(image(9))
    pbr = doc['materials'][0]['pbrMetallicRoughness']
    pbr['baseColorFactor'] = [0.25, 0.5, 0.75, 1.]
    if case == 'missing':
        sample.unlink()
    elif case == 'corrupt':
        sample.write_bytes(b'not an image')
    elif case == 'nested':
        doc['images'][0]['uri'] = 'missing/image.png'
    elif case == 'no_source':
        del doc['textures'][0]['source']
    elif case == 'no_index':
        pbr['baseColorTexture'] = {}
    elif case == 'no_images':
        del doc['images']
    elif case == 'no_materials':
        del doc['materials']
    elif case == 'material_range':
        doc['meshes'][0]['primitives'][0]['material'] = 9
    elif case == 'image_range':
        doc['textures'][0]['source'] = 10
    elif case == 'texture_range':
        pbr['baseColorTexture']['index'] = 4
    elif case == 'sampler_range':
        doc['samplers'] = [{}]
        doc['textures'][0]['sampler'] = 12
    elif case == 'no_uri':
        doc['images'] = [{}]
    elif case == 'no_view':
        doc['images'] = [dict(mimeType='image/png')]
    elif case == 'no_mime':
        doc['images'] = [dict(bufferView=0)]
    elif case == 'bad_view':
        doc['images'] = [dict(bufferView=9, mimeType='image/png')]
    elif case == 'name':
        doc['materials'][0]['name'] = 4
    elif case == 'solid':
        del pbr['baseColorTexture']
    path.write_text(json.dumps(doc))


def compare(cpp, rust):
    same = 0
    with tempfile.TemporaryDirectory() as temp:
        path = Path(temp) / 'colours.gltf'
        scene(path, 'solid')
        modes = ['assimp', 'scene', 'scene-paint']
        solid = {mode: dump(cpp, path, mode) for mode in modes}
        for case in FALLBACK + INVALID + ['textured', 'name']:
            scene(path, case)
            for mode in modes:
                a, b = (dump(exe, path, mode) for exe in (cpp, rust))
                valid = a.count(b'@f ') == 4
                if case in INVALID:
                    valid = a == b'@error\n'
                elif case in FALLBACK:
                    valid = valid and a == solid[mode]
                elif mode == 'scene':
                    valid = valid and a != solid[mode]
                if valid and a == b:
                    same += 1
                else:
                    print(case, mode, a[:24], b[:24], valid)
    print(f'{same}/51 glTF material dumps matched')
    return same == 51


if __name__ == '__main__':
    sys.exit(not compare(*sys.argv[1:]))
