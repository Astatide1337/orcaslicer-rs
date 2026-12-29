"""Compare the sidebar priority function with PlaterPresetComboBox::update."""
from pathlib import Path
import re
import subprocess
import tempfile

ref = Path.home() / '.local/share/orcaslicer-rs/reference/src/slic3r/GUI/PresetComboBoxes.cpp'
src = ref.read_text().split('void PlaterPresetComboBox::update()', 1)[1]
rust = Path('crates/gui/src/chooser.rs').read_text()
sections = re.findall(r'add_presets\(\w+, .*?L\("([^"]+)"\)', src.split('void TabPresetComboBox::update()', 1)[0])
# The native preset bundle exposes embedded, user and system presets only.
sections.remove('Bundle presets')
assert sections == re.findall(r'Self::\w+ => "(.*?)"', rust), sections
vectors = src[src.index('std::vector<wxString> filament_orders'):src.index('auto  add_presets')]
compare = src[src.index('std::sort(list.begin(), list.end(), [&filament_orders'):].split('});', 1)[0] + '});'
cpp = r"""
#include <algorithm>
#include <iostream>
#include <map>
#include <string>
#include <vector>
using wxString = std::string;
int main() {
    std::map<std::string,std::string> preset_filament_vendors, preset_filament_types;
    std::vector<const std::pair<const std::string,std::string>*> list;
    std::string name, vendor, material;
    while (std::getline(std::cin,name,'\t') && std::getline(std::cin,vendor,'\t') && std::getline(std::cin,material)) {
        preset_filament_vendors[name]=vendor;
        preset_filament_types[name]=material;
    }
    for(auto &row:preset_filament_vendors) list.push_back(&row);
""" + vectors + compare + r"""
    for(auto p:list) std::cout<<p->first<<"\n";
}
"""
rs = rust[rust.index('const PRIORITY'):rust.index('#[derive')] + rust[rust.index('fn rank'):rust.index('struct Row')] + r"""
fn main(){
    let mut rows=Vec::new();
    for line in std::io::stdin().lines() {
        let line=line.unwrap();
        let mut parts=line.split('\t');
        let name=parts.next().unwrap();
        rows.push((priority(name,parts.next().unwrap(),parts.next().unwrap()),name.to_owned()));
    }
    rows.sort();
    for (_,name) in rows {println!("{name}");}
}
"""
with tempfile.TemporaryDirectory() as tmp:
    cpp_bin, rs_bin = Path(tmp)/'cpp', Path(tmp)/'rs'
    subprocess.run(['c++', '-std=c++17', '-x', 'c++', '-', '-o', cpp_bin], input=cpp, text=True, check=True)
    subprocess.run(['rustc', '--edition=2024', '-', '-o', rs_bin], input=rs, text=True, check=True)
    names = re.findall(r'"([^"]+)"', vectors.split('};')[0])
    data = ''.join(f'{name}\tBambu\tPLA\n' for name in names)
    for i, vendor in enumerate(['Polymaker', 'Generic', 'Bambu', '', 'Other']):
        for j, material in enumerate(['PC', 'ABS', 'PLA', 'PETG', 'TPU', 'ASA']):
            data += f'{j}-{i} @Machine\t{vendor}\t{material}\n'
    expected, actual = [subprocess.check_output([path], input=data, text=True) for path in [cpp_bin, rs_bin]]
    assert expected == actual, (expected, actual)
    print(len(sections), 'sections and', len(actual.splitlines()), 'filament priorities matched')
