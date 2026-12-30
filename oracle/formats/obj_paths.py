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
    print(f'{same}/8 OBJ texture paths matched')
    return same == 8


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as folder:
        sys.exit(not compare(*sys.argv[1:], Path(folder)))
