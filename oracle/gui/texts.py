"""List the texts the window looks up in the catalogue that the original does not have.

With --original, lists the texts of the original's window that our source has nowhere, with their place: what is not
ported yet. Names of source files below src/slic3r limit the list."""
from collections import Counter
from pathlib import Path
import re
import sys

reference = Path.home() / '.local/share/orcaslicer-rs/reference'
sources = reference / 'src/slic3r'
unescape = lambda text: re.sub(r'\\(.)', lambda m: {'n': '\n', 't': '\t'}.get(m[1], m[1]), text)
known = set()
for entry in re.findall(r'^msgid(?:_plural)? ((?:".*"\n?)+)', (reference / 'localization/i18n/OrcaSlicer.pot').read_text(), re.M):
    known.add(unescape(''.join(re.findall(r'"(.*)"', entry))))
flat = lambda text: ' '.join(text.split())


def original(names):
    """The texts of the original that are nowhere in our source."""
    ours = ''.join(path.read_text() for path in Path('crates').glob('**/*') if path.suffix in ('.rs', '.tsv'))
    ours = flat(unescape(re.sub(r'\\\n\s*', '', ours)))
    paths = [sources / name for name in names] or sorted([*sources.rglob('*.cpp'), *sources.rglob('*.hpp')])
    counts = Counter()
    for path in paths:
        code = re.sub(r'^[ \t]*//.*$', '', path.read_text(errors='replace'), flags=re.M)
        code = re.sub(r'/\*.*?\*/', lambda m: '\n' * m[0].count('\n'), code, flags=re.S)
        seen = set()
        for match in re.finditer(r'\b(?:_L|_u8L|_L_CTX|_|L)\(\s*(?:L\()?((?:\s*"(?:[^"\\]|\\.)*")+)', code):
            text = flat(unescape(''.join(re.findall(r'"((?:[^"\\]|\\.)*)"', match[1]))))
            if len(text) < 3 or text in seen or text in ours:
                continue
            seen.add(text)
            counts[path] += 1
            print(f'{path.relative_to(sources)}:{code[:match.start()].count(chr(10)) + 1}: {text}')
    for path, count in counts.most_common(40):
        print(f'{count:5} {path.relative_to(sources)}', file=sys.stderr)
    print(sum(counts.values()), 'texts of the original are not in our source', file=sys.stderr)


if sys.argv[1:2] == ['--original']:
    original(sys.argv[2:])
    sys.exit()
literal = r'"((?:[^"\\]|\\.)*)"'
missing = {}
for path in sorted(Path('crates').glob('*/src/**/*.rs')):
    code = path.read_text()
    code = re.split(r'\n#\[cfg\(test\)\]\nmod \w+ \{', code)[0]
    for match in re.finditer(r'\btr\(\s*' + literal, code):
        text = unescape(re.sub(r'\\\n\s*', '', match[1]))
        if text not in known:
            missing.setdefault(text, f'{path}:{code[:match.start()].count(chr(10)) + 1}')
for text, place in missing.items():
    print(place, repr(text))
print(len(missing), 'texts are not in the original')
sys.exit(bool(missing))
