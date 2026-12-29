"""Build the two GLGizmoCut methods without the rendering dependencies."""
from pathlib import Path
import sys

source = (Path.home()/".local/share/orcaslicer-rs/reference/src/slic3r/GUI/Gizmos/GLGizmoCut.cpp").read_text()
methods = []
for sig in ("indexed_triangle_set GLGizmoCut3D::get_connector_mesh(",
            "void GLGizmoCut3D::apply_cut_connectors("):
    start = source.index(sig)
    methods.append(source[start:source.index("\n}", start)+2])
driver = Path(__file__).with_name("connector.cpp").read_text()
Path(sys.argv[1]).write_text(driver.replace("// CONNECTOR_METHODS","\n".join(methods)))
