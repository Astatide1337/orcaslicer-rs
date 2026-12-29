"""Compare compound NanoSVG profiles, nested transforms and stroked outlines."""
import random
import sys
import tempfile
from pathlib import Path
from compare import dump, rust


def cases(rng):
    w, h = rng.randrange(30, 110), rng.randrange(30, 110)
    x, y = rng.randrange(3, 12), rng.randrange(3, 12)
    a, b = w - x*2, h - y*2
    yield 'compound', f'<path d="M0 0h{w}v{h}H0Z M{x} {y}v{b}h{a}v-{b}Z"/>'
    yield 'group', (f'<g transform="translate({x},{y})"><g transform="scale(0.75)">'
                    f'<rect style="fill:#0fa" width="{w}" height="{h}"/></g></g>')
    style = f'fill="none" stroke="black" stroke-width="{x}"'
    yield 'line', f'<line {style} x1="{x}" y1="{y}" x2="{w}" y2="{h}"/>'
    yield 'stroke', f'<path {style} d="M{x} {y}H{w}V{h}"/>'
    yield 'ring', f'<rect {style} x="{x}" y="{y}" width="{w}" height="{h}"/>'
    yield 'round', f'<rect rx="{x}" ry="{y}" width="{w}" height="{h}"/>'
    yield 'arc', f'<path d="M0 0 A{w} {h} 0 0 1 {w} {h} H0 Z"/>'
    yield 'polyline' , f'<polyline {style} points="0,0 {w},0 {w},{h} {x},{y}"/>'


def compare(cpp, seed, count):
    rng = random.Random(seed)
    same = total = 0
    with tempfile.TemporaryDirectory() as root:
        for i in range(count):
            for kind, shape in cases(rng):
                path = Path(root) / f'{kind}.svg'
                path.write_text('<svg xmlns="http://www.w3.org/2000/svg" width="200mm" height="200mm" '
                                f'viewBox="0 0 200 200">{shape}</svg>')
                a, b = (dump(exe, path, 'svg') for exe in (cpp, rust))
                if a != b:
                    print(kind, i, a.count(b'@f '), b.count(b'@f '), flush=True)
                same += a == b
                total += 1
    print(f'{same} of {total} identical')
    return same != total


if __name__ == '__main__':
    sys.exit(compare(sys.argv[1], int(sys.argv[2]), int(sys.argv[3])))
