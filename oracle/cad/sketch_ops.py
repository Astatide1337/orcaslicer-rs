"""Compare complete serialized sketch records after mirror and offset."""
from pathlib import Path
import random
import subprocess
import sys
import tempfile


def check(reference, rust, mode):
    rng = random.Random(174)
    cases = []
    for i in range(128):
        axis = [rng.uniform(-20, 20) for _ in range(4)]
        if i % 8 == 0:
            axis = [0, 0, 0, 1]
        elif i % 8 == 1:
            axis[2:] = axis[:2]
        cases.append(' '.join(map(str, [*axis, rng.uniform(-6, 6)])))
    params = ('\n'.join(cases) + '\n').encode()
    with tempfile.TemporaryDirectory() as temp:
        path = Path(temp) / 'input.bin'
        source = subprocess.check_output([rust, '--sketch-input', mode])
        path.write_bytes(source)
        expected = subprocess.check_output([reference, '--sketch-ops', path], input=params)
        actual = subprocess.check_output([rust, '--sketch-ops', path], input=params)
    if int.from_bytes(source[4:8], 'little') != 128 or len(expected) <= len(source):
        raise ValueError('empty or incomplete operation corpus')
    if actual != expected:
        first = next((i for i, (a, b) in enumerate(zip(actual, expected)) if a != b),
                     min(len(actual), len(expected)))
        raise ValueError(('first differing byte', first, len(expected), len(actual)))
    print(f'{mode}: 128 mirrored and offset sketches matched, {len(actual)} recipe bytes')
    return actual


if __name__ == '__main__':
    closed = check(*sys.argv[1:], 'closed')
    opened = check(*sys.argv[1:], 'open')
    # Ignore the serialized setting here only to make sure geometry changed.
    # Both complete streams have already been compared with the reference.
    if closed[:-1] == opened[:-1]:
        raise ValueError('changing auto-close had no effect on offset corners')
