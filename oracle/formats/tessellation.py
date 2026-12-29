"""tessellation.py CPP MODE paths... reports exact equality and geometry counts."""
import sys
from pathlib import Path
from compare import dump, rust


def summary(data):
    return tuple(data.count(key) for key in (b'@volume ',b'@v ',b'@f '))


if __name__ == '__main__':
    cpp,mode,*paths=sys.argv[1:]
    same=0
    for path in paths:
        a,b=(dump(exe,Path(path),mode) for exe in (cpp,rust))
        print(Path(path).name, 'reference', summary(a), 'Rust', summary(b), 'identical', a==b)
        same+=a==b
    print(f'{same} of {len(paths)} identical (volumes, vertices, faces)')
    sys.exit(same!=len(paths))
