"""Extract the exact GLGizmoMeasure formatters and unit conversion."""
from pathlib import Path
import sys

root = Path.home() / ".local/share/orcaslicer-rs/reference/src/slic3r/GUI/Gizmos"
src = (root / "GLGizmoMeasure.cpp").read_text()
scale = next(line for line in (root / "GizmoObjectManipulation.cpp").read_text().splitlines()
             if line.startswith("const double GizmoObjectManipulation::mm_to_in ="))
start = src.index("std::string GLGizmoMeasure::format_double(")
end = src.index("std::string GLGizmoMeasure::surface_feature_type_as_string", start)
Path(sys.argv[1]).write_text("""#include "libslic3r/Point.hpp"
#include <cstdio>
#include <iostream>
using namespace Slic3r;
""" + scale.replace("GizmoObjectManipulation::", "") + "\n" + src[start:end].replace("GLGizmoMeasure::", "") + """
int main() {
    bool inches;
    Vec3d v;
    while (std::cin >> inches >> v.x() >> v.y() >> v.z()) {
        double d = v.norm();
        if (inches) {d *= mm_to_in; v *= mm_to_in;}
        std::cout << format_double(d) << (inches ? " in" : " mm") << "|" << format_vec3(v) << std::endl;
    }
}
""")
