"""Compile the two non-rendering patch methods with wireframe disabled."""
import sys
from pathlib import Path

base = Path.home()/".local/share/orcaslicer-rs/reference/src/slic3r/GUI/Gizmos"
gui = (base/"GLGizmoPainterBase.cpp").read_text()
methods = []
for signature in ("bool TrianglePatch::is_fragment() const",
                  "void TriangleSelectorPatch::update_selector_triangles()",
                  "void TriangleSelectorPatch::update_triangles_per_patch()"):
    start = gui.index(signature)
    methods.append(gui[start:gui.index("\n}", start)+2])
source = "\n".join("    bool using_wireframe = false;" if "bool using_wireframe =" in line else line
                   for line in "\n".join(methods).splitlines())
driver = Path(__file__).with_name("paint.cpp").read_text()
Path(sys.argv[1]).write_text(driver.replace("// PATCH_METHODS", source))
