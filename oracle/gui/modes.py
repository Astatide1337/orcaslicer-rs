"""Compare GUI_App mode conversions without starting wx or opening a user profile."""
from pathlib import Path
import re
import subprocess
import tempfile

cpp = (Path.home() / '.local/share/orcaslicer-rs/reference/src/slic3r/GUI/GUI_App.cpp').read_text()
rust = Path('crates/gui/src/mode.rs').read_text()
values = ['simple', 'advanced', 'expert', 'develop', '', 'Advanced', 'invalid', ' expert']
c = """#include <iostream>
#include <string>
enum ConfigOptionMode { comSimple, comAdvanced, comExpert, comDevelop };
""" + cpp[cpp.index('ConfigOptionMode saved_mode_from_string'):cpp.index('\n}', cpp.index('std::string effective_mode_to_string')) + 2] + """
int main(int argc, char **argv) {
    for (int i = 1; i < argc; ++i)
        std::cout << saved_mode_to_string(saved_mode_from_string(argv[i])) << '\\n';
    std::cout << effective_mode_to_string(comDevelop) << '\\n';
}
"""
rs = """fn main() { probe::run() }
mod probe { pub enum Mode { Simple, Advanced, Expert, Develop }
""" + rust[rust.index('fn saved('):rust.index('impl Desktop')] + """
pub fn run() {
    for value in std::env::args().skip(1) { println!("{}", name(saved(&value))); }
    println!("{}", name(Mode::Develop));
}
}
"""
with tempfile.TemporaryDirectory() as tmp:
    results = []
    for tool, suffix, source in [('c++', 'cpp', c), ('rustc', 'rs', rs)]:
        path = Path(tmp) / ('modes.' + suffix)
        path.write_text(source)
        exe = path.with_suffix('')
        subprocess.run([tool, path, '-o', exe], check=True)
        results.append(subprocess.check_output([exe, *values]))
    if results[0] != results[1]:
        raise SystemExit(f'GUI_App mode mismatch: {results}')
print(len(values), 'saved modes and developer override matched')
for field, key in [('sys', 'system'), ('modified', 'modified')]:
    line = re.search(r'm_color_label_' + field + r'\s*= is_dark_mode \? (.*);', cpp)[1]
    expected = [tuple(bytes.fromhex(x)) for x in re.findall(r'#([A-F0-9]{6})', line)]
    text = rust.split(key + ': colour(', 1)[1].split('),\n            ', 1)[0]
    actual = [tuple(map(int, v.split(','))) for v in re.findall(r'Color32::from_rgb\(([^)]*)\)', text)]
    if len(expected) != 2 or not actual or expected != (actual * 2)[:2]:
        raise SystemExit(f'{field}: expected {expected}, got {actual}')
print('Dark and light system and modified colours matched')
