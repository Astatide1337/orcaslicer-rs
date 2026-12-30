"""OBJ map_Kd uses portable separators but no URI decoding or basename fallback."""
import random
import sys
import tempfile
from pathlib import Path

from compare import dump, sample


def compare(cpp, rust, root):
    model = sample(root, random.Random(19), 2)
    mtl = root / 'colors.mtl'
    original = mtl.read_text()
    base = dump(cpp, model, 'texture')
    if base.count(b'@sample ') != 12:
        raise ValueError('expected all cube faces to sample the texture')
    folder = root / 'Images'
    folder.mkdir()
    pixels = (root / 'sample.png').read_bytes()
    for name in ('Paint.png', 'Duplicate.png', 'duplicate.PNG'):
        (folder / name).write_bytes(pixels)
    cases = [
        ('Images/Paint.png', True),
        ('images/PAINT.png', True),
        (r'images\Paint.png', True),
        ('Images/Duplicate.png', True),
        ('Images/DUPLICATE.png', False),
        ('Images/%50aint.png', False),
        ('old/sample.png', False),
        ('missing.png', False),
    ]
    same = 0
    for name, textured in cases:
        mtl.write_text(original.replace('sample.png', name))
        a, b = (dump(exe, model, 'texture') for exe in (cpp, rust))
        if a == b and (a == base if textured else a == b'@error\n'):
            same += 1
        else:
            print(name, a[:40], b[:40], a == base)
    # A nonempty but undecodable image still has a texture index.
    # Keep its Kd fallback distinct from a texture that was never loaded.
    mtl.write_text('newmtl c0\nKd 0.25 0.5 0.75\nmap_Kd broken.png\n')
    for data in [b'', b'not a png', b'\xff\xd8\xff\xd9']:
        (root / 'broken.png').write_bytes(data)
        a, b = (dump(exe, model, 'texture') for exe in (cpp, rust))
        valid = a.count(b'@sample 63 127 191\n') == 12 if data else a == b'@error\n'
        if valid and a == b:
            same += 1
        else:
            print('invalid image', data, a[:40], b[:40])
    mtl.write_text(mtl.read_text() + 'newmtl c1\nKd 0 1 0\nmap_Kd sample.png\n')
    model.write_text(model.read_text().replace('usemtl c0', 'usemtl c1', 6))
    a, b = (dump(exe, model, 'texture') for exe in (cpp, rust))
    expected = base.splitlines()[:6] + [b'@sample 63 127 191'] * 6
    if a == b and [line for line in a.splitlines() if line.startswith(b'@sample ')] == expected:
        same += 1
    else:
        print('mixed', a[:160], b[:160])
    print(f'{same}/12 OBJ texture paths matched')
    return same == 12


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as folder:
        sys.exit(not compare(*sys.argv[1:], Path(folder)))
