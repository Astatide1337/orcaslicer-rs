"""Compile the original volume type tests and name validator without wx."""
from pathlib import Path
import subprocess
import tempfile

src = Path.home() / '.local/share/orcaslicer-rs/reference/src'
gui = src / 'slic3r/GUI'
model = (src / 'libslic3r/Model.hpp').read_text()
objects = (gui / 'GUI_ObjectList.cpp').read_text()
plater = (gui / 'Plater.cpp').read_text()
rows = Path('crates/gui/src/tree/rows.rs').read_text()
lib = Path('crates/model/src/lib.rs').read_text()


def section(text, start, end):
    a = text.index(start)
    return text[a:text.index(end, a)]


cpp = '#include <cstring>\n#include <iostream>\n' + section(model, 'enum class ModelVolumeType', '// A printable object')
cpp += 'bool compatible(ModelVolumeType dragged_item_v_type,ModelVolumeType item_v_type) {\n'
cpp += section(objects, 'if (dragged_item_v_type == item_v_type', 'bool only_one_solid_part')
# Two solid parts in slots zero and one. A solid can always move to slot zero.
cpp += 'return true;\n}\n'
cpp += 'bool invalid' + section(plater, 'bool Plater::has_illegal_filename_characters(const std::string& name)', '\n}').split('characters', 1)[1] + '\n}\n'
cpp += """
int main() {
    for (int i=0;i<11;++i)
        for (int j=0;j<11;++j)
            std::cout << compatible(ModelVolumeType(i), ModelVolumeType(j));
    for (int i=0;i<128;++i) std::cout << invalid(std::string(1,char(i)));
}
"""
rs = section(lib, '#[derive(Debug, Clone, Copy, PartialEq, Eq)]\n#[repr(i32)]\npub enum ModelVolumeType', '#[derive(Debug, Clone, Default)]')
rs += 'use ModelVolumeType as Kind;\n' + section(rows, 'fn compatible(', 'enum Move')
rs += section(rows, 'pub(crate) fn invalid(', 'pub(crate) fn warning(')
variants = section(lib, 'pub enum ModelVolumeType {', '\n}').splitlines()[2:]
rs += 'fn main(){let kinds=[' + ','.join('Kind::' + x.strip().rstrip(',') for x in variants) + '];'
rs += """
    for a in kinds { for b in kinds {print!("{}", compatible(a,b) as u8);} }
    for i in 0..128u8 {print!("{}", invalid(&char::from(i).to_string()) as u8);}
}
"""
with tempfile.TemporaryDirectory() as root:
    outputs = []
    for compiler, suffix, source in [('c++', 'cpp', cpp), ('rustc', 'rs', rs)]:
        path = Path(root) / ('rows.' + suffix)
        path.write_text(source)
        exe = path.with_suffix('')
        subprocess.run([compiler, path, '-o', exe], check=True)
        outputs.append(subprocess.check_output([exe]))
    if outputs[0] != outputs[1] or len(outputs[0]) != 121 + 128:
        raise SystemExit(f'Row rules differ: {outputs}')
print('121 volume type pairs and 128 name characters matched')
