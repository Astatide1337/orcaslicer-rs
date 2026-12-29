"""Run the original object-list predicates on a single selected row without wx."""
from pathlib import Path
import subprocess
import tempfile

source = (Path.home() / '.local/share/orcaslicer-rs/reference/src/slic3r/GUI/GUI_ObjectList.cpp').read_text()


def body(name):
    start = source.index(name)
    return source[start:source.index('\n}', start) + 2]


cpp = r'''
#include <algorithm>
#include <cmath>
#include <cstdio>
#include <vector>
constexpr double PI = M_PI;
enum ItemType {itObject=1, itVolume};
using wxDataViewItem = ItemType;
struct ModelVolume {
    bool split;
    bool is_splittable() const {return split;}
};
struct ObjectList {
    std::vector<ModelVolume*> volumes;
    ItemType item;
    ObjectList* m_objects_model = this;
    std::vector<ObjectList*> objects = {this};
    std::vector<ObjectList*>* m_objects = &objects;
    int get_selected_obj_idx() const {return 0;}
    ItemType GetSelection() {return item;}
    ItemType GetItemType(ItemType t) {return t;}
    ItemType GetParent(ItemType) {return itObject;}
    int GetVolumeIdByItem(ItemType t){return t==itVolume ? 0 : -1;}
    bool get_volume_by_item(const wxDataViewItem&, ModelVolume*&);
    bool is_splittable(bool);
    bool can_merge_to_single_object() const;
};
''' + body('static double primitive_angle_step(') + '\n' + body('bool ObjectList::get_volume_by_item(') + '\n' + body('bool ObjectList::is_splittable(') + '\n' + body(
    'bool ObjectList::can_merge_to_single_object(') + r'''
int main(){
    for(int n=1;n<=32;n++)
        for(auto item:{itObject,itVolume})
            for(bool split:{false,true}){
                ObjectList o;
                ModelVolume v{split};
                o.item=item;
                o.volumes.resize(n,&v);
                printf("%d%d%d\n",o.is_splittable(true),o.is_splittable(false),o.can_merge_to_single_object());
            }
    for(int i=-100;i<=100;i++)printf("%.17g\n",primitive_angle_step(std::ldexp(1.,i)));
}
'''
rust = (Path('crates/gui/src/object_rules.rs').read_text() + r'''
fn main(){
    for n in 1..=32{
        for part in [false,true] {
            for d in [false,true]{
                println!("{}{}{}", split(part,n,d,true) as u8, split(part,n,d,false) as u8, can_merge(n) as u8);
            }
        }
    }
    for i in -100..=100{println!("{}",step(2f64.powi(i)));}
}
''')
with tempfile.TemporaryDirectory() as directory:
    root = Path(directory)
    outputs = []
    for suffix, text, compiler in [('cpp', cpp, ['c++', '-std=c++17']), ('rs', rust, ['rustc', '--edition=2024'])]:
        path = root / ('rules.' + suffix)
        path.write_text(text)
        exe = root / suffix
        subprocess.run([*compiler, path, '-o', exe], check=True)
        outputs.append(subprocess.check_output([exe], text=True).splitlines())
    for i, (expected, actual) in enumerate(zip(*outputs, strict=True)):
        if (expected != actual if i < 128 else float(expected) != float(actual)):
            raise SystemExit(f'row {i}: {expected} differs from {actual}')
    print('128 split/merge combinations and 201 primitive angles matched')
