"""List the texts the window looks up in the catalogue that the original does not have."""
from pathlib import Path
import re
import sys

reference = Path.home() / '.local/share/orcaslicer-rs/reference'
unescape = lambda text: re.sub(r'\\(.)', lambda m: {'n': '\n', 't': '\t'}.get(m[1], m[1]), text)
known = set()
for entry in re.findall(r'^msgid(?:_plural)? ((?:".*"\n?)+)', (reference / 'localization/i18n/OrcaSlicer.pot').read_text(), re.M):
    known.add(unescape(''.join(re.findall(r'"(.*)"', entry))))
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
