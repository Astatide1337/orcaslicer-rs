"""Compare each release MO key through GUI/I18N.hpp and the Rust GUI dictionary."""
from pathlib import Path
from struct import unpack_from
import subprocess
import sys

root, reference, rust = map(Path, sys.argv[1:])
requests = set()
languages = sorted((root / 'i18n').glob('*/OrcaSlicer.mo'))
assert languages
for path in languages:
    data = path.read_bytes()
    count, offset = unpack_from('<II', data, 8)
    for index in range(1, count):
        size, start = unpack_from('<II', data, offset + index * 8)
        ctx, _, key = data[start:start+size].rpartition(b'\x04')
        one, _, many = key.partition(b'\0')
        assert not (ctx and many)
        for n in ([0, 1, 2, 3, 4, 5, 10, 11, 12, 14, 19, 20, 21, 22, 25, 101, 112] if many else [1]):
            requests.add((ctx, one, many, str(n).encode()))
rows = sorted(requests)
payload = b''.join(b'\0'.join(row) + b'\0' for row in rows)
errors = 0
for path in languages:
    lang = path.parent.name
    def run(exe, directory):
        result = subprocess.check_output([exe, directory, lang], input=payload).split(b'\0')
        assert len(result) == len(rows) + 1
        return result[:-1]
    expected = run(reference, root / 'i18n')
    actual = run(rust, root)
    diff = [i for i, (a, b) in enumerate(zip(expected, actual)) if a != b]
    errors += len(diff)
    if diff:
        i = diff[0]
        print(lang, len(diff), rows[i], expected[i].decode()[:100], actual[i].decode()[:100])
print(len(languages), 'catalogues,', len(rows)*len(languages), 'lookups,', errors, 'differences')
sys.exit(bool(errors))
