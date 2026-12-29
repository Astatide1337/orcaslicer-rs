"""tessellation.py CPP MODE paths... reports exact equality, mesh counts and bounds."""
import struct
import sys
from pathlib import Path
from compare import dump, rust


def summary(data):
    return tuple(data.count(key) for key in (b'@volume ',b'@v ',b'@f '))


def bounds(data):
    # Project replay writes row-major 3x4 volume matrices and centred float coordinates.
    low,high = [float('inf')]*3,[float('-inf')]*3
    matrix=None
    for line in data.splitlines():
        if line.startswith(b'@t '):
            matrix = struct.unpack('>12d',bytes.fromhex(line[3:].decode()))
        if line.startswith(b'@v '):
            vertex=(*struct.unpack('>3f',bytes.fromhex(line[3:].decode())),1.)
            for i in range(3):
                x=sum(matrix[4*i+j]*v for j,v in enumerate(vertex))
                low[i],high[i]=min(low[i],x),max(high[i],x)
    return low+high if low[0] <= high[0] else None


if __name__ == '__main__':
    cpp,mode,*paths=sys.argv[1:]
    same=0
    for path in paths:
        a,b=(dump(exe,Path(path),mode) for exe in (cpp,rust))
        low,high=bounds(a),bounds(b)
        error=max(abs(x-y) for x,y in zip(low,high)) if low and high else None
        print(Path(path).name, 'reference', summary(a), 'Rust', summary(b), 'identical', a==b, 'max bound delta mm',error)
        same+=a==b
    print(f'{same} of {len(paths)} identical (volumes, vertices, faces)')
    sys.exit(same!=len(paths))
