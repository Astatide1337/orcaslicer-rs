"""Extract desktop tables from the pinned source, or compare the checked-in copies."""
from pathlib import Path
import re
import sys

gui = Path.home() / '.local/share/orcaslicer-rs/reference/src/slic3r/GUI'
out = Path('crates/gui/src')


def compare(name, rows):
    data = ''.join('\t'.join(row).rstrip() + '\n' for row in rows)
    path = out / (name + '.tsv')
    if '--write' in sys.argv:
        path.write_text(data)
    if path.read_text() != data:
        sys.exit(f'{path} differs from reference')
    print(name, len(rows), 'matched')


source = (gui / 'Shortcuts.cpp').read_text()
keys = dict(re.findall(r'constexpr KeyChord (\w+)\{ (.*?) \};', source))
rows = []
for line in source.splitlines():
    if not re.match(r'    (SHORTCUT|STEPPING|REPEATING)\(', line):
        continue
    key, name, contexts, chord = re.search(r'"(\w+)",\s+L\("(.*?)"\),\s+([^,]+),\s+(.*)\),', line).groups()
    chord = keys.get(chord, chord.strip('{} '))
    button, _, modifiers = chord.partition(', ')
    parts = modifiers.title().split('_') if modifiers else []
    rows.append((key, name, contexts, '+'.join(parts + [button.strip("'").removeprefix('WXK_')])))
compare('shortcuts', rows)
tabs = re.findall(r'_L\("([^"]+)"\), "(tab_\w+_active)"', (gui / 'MainFrame.cpp').read_text())
compare('tabs', list(dict.fromkeys(tabs)))

# Compile the non-wx Camera methods verbatim. The viewport supplies min_zoom.
import subprocess
import tempfile
header = (gui / 'Camera.hpp').read_text()
source = (gui / 'Camera.cpp').read_text()
unit = """
#include <algorithm>
#include <iostream>
#include <iomanip>
struct Camera {
    double m_zoom, minimum;
    double min_zoom() const { return minimum; }
    static double ZoomUnit;
    void set_zoom(double);
""" + '\n'.join(line for line in header.splitlines() if 'void update_zoom(' in line or 'double max_zoom()' in line) + """
};
""" + re.search(r'double Camera::ZoomUnit = .*?;', source)[0] + '\n' + re.search(r'void Camera::set_zoom\(.*?\n}', source, re.S)[0] + """
int main() {
    std::cout << std::setprecision(17);
    for (double scale : {0.5, 1., 42., 200., 250.})
        for (int step = -8; step <= 8; ++step) {
            Camera camera{scale, 0.5};
            camera.update_zoom(step);
            std::cout << scale << "\\t" << step << "\\t" << camera.m_zoom << "\\n";
        }
}
"""
with tempfile.TemporaryDirectory() as temp:
    binary = Path(temp) / 'camera'
    subprocess.run(['c++', '-std=c++17', '-x', 'c++', '-', '-o', binary], input=unit, text=True, check=True)
    compare('zoom', [line.split('\t') for line in subprocess.check_output([binary], text=True).splitlines()])

# Only literal controls. Widget factories with computed keys need their own port.
layout = []
kind = page = group = ''
for line in (gui / 'Tab.cpp').read_text().splitlines():
    line = line.split('//')[0]
    if m := re.match(r'\w+ (Tab\w*)::(\w+)\(', line):
        kind = {'TabPrint': 'Process', 'TabFilament': 'Filament', 'TabPrinter': 'Printer'}.get(m[1], '')
        page = group = ''
    if not kind:
        continue
    if m := re.search(r'add_options_page\(L\("([^"]+)"', line):
        page, group = m[1], ''
    if m := re.search(r'new_optgroup\(L\("([^"]+)"', line):
        group = m[1]
    if page:
        for key in re.findall(r'(?:append_single_option_line|get_option|create_option_line)\(\s*"(\w+)"', line):
            layout.append((kind, page, group, key))
compare('layout', layout)

# Match each reported processing milestone to its source percentage and message.
engine = gui.parents[1] / 'libslic3r'
cpp = '\n'.join((engine / name).read_text() for name in ('PrintObject.cpp', 'PrintObjectSlice.cpp', 'Print.cpp'))
stages = set(re.findall(r'set_status\((\d+), L\("([^"]+)"\)', cpp))
stages.update((percent, text) for text, percent in re.findall(
    r'message = L\("(Generating G-code)"\);\s*this->set_status\((\d+), message\)', cpp))
rust = Path('crates/export/src/plate.rs').read_text() + Path('crates/cli/src/slice.rs').read_text()
reported = set(re.findall(r'progress\((\d+), "([^"]+)"\)', rust))
if not reported or reported - stages:
    sys.exit(f'unmatched processing milestones: {reported - stages}')
print(len(reported), 'processing milestones matched')
