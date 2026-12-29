"""Build the two GLGizmoCut methods without the rendering dependencies."""
from pathlib import Path
import sys

source = (Path.home()/".local/share/orcaslicer-rs/reference/src/slic3r/GUI/Gizmos/GLGizmoCut.cpp").read_text()
methods = []
placement = '--placement' in sys.argv
methods_to_copy = (["bool GLGizmoCut3D::is_outside_of_cut_contour(", "bool GLGizmoCut3D::is_conflict_for_connector("]
                   if placement else ["void GLGizmoCut3D::apply_cut_connectors("])
for sig in ["indexed_triangle_set GLGizmoCut3D::get_connector_mesh(", *methods_to_copy]:
    start = source.index(sig)
    methods.append(source[start:source.index("\n}", start)+2])
driver = Path(__file__).with_name("placement.cpp" if placement else "connector.cpp").read_text()
Path(sys.argv[1]).write_text(driver.replace("// CONNECTOR_METHODS","\n".join(methods)))
