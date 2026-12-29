"""Verify the editor's built-in and per-setting names, types and order."""
from pathlib import Path
import re
import sys

root = Path.home() / '.local/share/orcaslicer-rs/reference/src/libslic3r'
source = (root / 'PrintConfig.cpp').read_text()
groups = [
    ('ReadOnlySlicingStates', '[Global] Slicing State/Read Only'),
    ('ReadWriteSlicingStates', '[Global] Slicing State/Read Write'),
    ('OtherSlicingStates', 'Slicing State'),
    ('PrintStatistics', 'Print Statistics'),
    ('ObjectsInfo', 'Objects Info'),
    ('Dimensions', 'Dimensions'),
    ('Temperatures', 'Temperatures'),
    ('Timestamps', 'Timestamps'),
    ('OtherPresets', 'Presets'),
]


def definitions(name):
    name += 'ConfigDef'
    body = re.search(rf'{name}::{name}\(\)\s*\{{(.*?)\n}}', source, re.S)[1]
    return dict(re.findall(r'(?:this->add|new_def)\("([^"]+)",\s*(co\w+)\b', body))


def row(group, name, kind):
    return f'{group}\t{name}{"[]" if kind.endswith("s") else ""}\n'


rows = []
for name, group in groups:
    rows.extend(row(group, key, kind) for key, kind in sorted(definitions(name).items()))
specific = definitions('CustomGcodeSpecific')
mapping = source.split('s_CustomGcodeSpecificPlaceholders{', 1)[1].split('\n};', 1)[0]
for key, names in re.findall(r'\{"([^"]+)",\s*\{([^}]*)\}\}', mapping):
    rows.extend(row('@' + key, name, specific[name])
                for name in re.findall(r'"([^"]+)"', names)
                if specific.get(name, 'coNone') != 'coNone')
table = Path('crates/gui/src/placeholders.tsv')
expected = ''.join(rows)
if '--write' in sys.argv:
    table.write_text(expected)
if table.read_text() != expected:
    sys.exit(f'{table} differs from reference')
print(len(rows), 'placeholder rows match')
