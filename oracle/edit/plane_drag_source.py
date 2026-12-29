"""Reuse the cut-plane drag computation with supplied world rays and snap key."""
from pathlib import Path
import sys

root = Path.home() / ".local/share/orcaslicer-rs/reference/src/slic3r/GUI/Gizmos"
source = (root / "GLGizmoCut.cpp").read_text()
start = source.index("    if (starting_vec.norm() != 0.0)", source.index("void GLGizmoCut3D::dragging_grabber_move"))
end = source.index("    if (shift != Vec3d::Zero())", start)
assert "m_snap_step{ 1.0 }" in (root / "GLGizmoCut.hpp").read_text()
drag = source[start:end].replace("wxGetKeyState(WXK_SHIFT)", "snap")
Path(sys.argv[1]).write_text("""#include "libslic3r/Line.hpp"
#include <iostream>
#include <iomanip>
using namespace Slic3r;
int main(){
    struct {Linef3 mouse_ray;} data;
    Vec3d starting_drag_position, starting_vec;
    bool snap;
    const double m_snap_step = 1.;
    auto read=[](Vec3d &p){return bool(std::cin>>p.x()>>p.y()>>p.z());};
    while(std::cin>>snap && read(starting_drag_position) && read(starting_vec) && read(data.mouse_ray.a) && read(data.mouse_ray.b)){
        double projection=0.;
""" + drag + """
        std::cout<<std::setprecision(17)<<shift.x()<<' '<<shift.y()<<' '<<shift.z()<<std::endl;
    }
}""")
