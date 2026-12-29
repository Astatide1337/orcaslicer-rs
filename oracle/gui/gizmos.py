"""Extract ordered gizmo names, shortcut keys and icons, and check the source defaults."""
from pathlib import Path
import re
import sys

gui = Path.home() / '.local/share/orcaslicer-rs/reference/src/slic3r/GUI'
src = gui / 'Gizmos'
out = Path('crates/gui/src/gizmo')
keys = {name:(ident, key) for name, ident, key in re.findall(
    r'SHORTCUT\((Gizmo\w+),\s+"([^"]+)",.*?PLATER,\s+\{ \'(.)\' \}', (gui / 'Shortcuts.cpp').read_text())}
rows = []
for ctor, args in re.findall(r'^    m_gizmos.emplace_back\(new GLGizmo(\w+)\((.*)\)\);', (src/'GLGizmosManager.cpp').read_text(), re.M):
    name = ctor.removesuffix('3D')
    source = (src/f'GLGizmo{name}.cpp').read_text()
    get = source.split('::on_get_name() const',1)[1]
    label = re.search(r'_u8L(?:_CONTEXT)?\("([^"]+)"',get)[1]
    icons = re.findall(r'"([^"]+)\.svg"',args)
    shortcut = re.search(r'm_shortcut\s*=\s*Shortcut::(\w+)',source)
    ident,key = keys[shortcut[1]] if shortcut else (name.lower(),'')
    rows.append((ident,label,icons[-1] if icons else '-',key))
path = out/'tools.tsv'
text = ''.join('\t'.join(row).rstrip()+'\n' for row in rows)
if '--write' in sys.argv:
    path.write_text(text)
if path.read_text()!=text:
    sys.exit(f'{path} differs from GLGizmosManager')
print(len(rows),'gizmo entries matched')
