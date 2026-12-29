"""Extract the pinned texture palette lookup and colour distance verbatim."""
from pathlib import Path
import sys

root = Path.home() / ".local/share/orcaslicer-rs/reference/src/slic3r"
gui = (root / "GUI/Gizmos/GLGizmoTextureDisplacement.cpp").read_text()
color = (root / "Utils/ColorSpaceConvert.cpp").read_text()


def function(source, signature):
    start = source.index(signature)
    return source[start:source.index("\n}", start) + 2]


Path(sys.argv[1]).write_text("\n".join([
    """#define NANOSVG_IMPLEMENTATION
#include "libslic3r/NSVGUtils.hpp"
#include "libslic3r/TextureDisplacement.hpp"
#include <tbb/global_control.h>
#include <tbb/parallel_for.h>
#include <iostream>
using namespace Slic3r;
using PaletteEntry = PrintableColor;
""",
    *(line for line in gui.splitlines() if line.startswith(("constexpr int PALETTE_LUT_EDGE", "constexpr float PREFER_PURE_DE"))),
    function(color, "float DeltaE00("),
    function(gui, "static Vec3f srgb_to_lab("),
    function(gui, "ColorQuantizeFn GLGizmoTextureDisplacement::make_palette_quantizer(").replace("GLGizmoTextureDisplacement::", ""),
    """int main() {
    tbb::global_control limit(tbb::global_control::max_allowed_parallelism, 2);
    int n;
    while (std::cin >> n) {
        std::vector<PaletteEntry> entries(n);
        for (auto &p : entries) {
            int r,g,b;
            std::cin >> r >> g >> b >> p.b;
            p.rgb = Vec3f(r,g,b) / 255.f;
        }
        auto lookup = make_palette_quantizer(entries);
        for (int i = 0; i < 24*24*24; ++i) {
            auto value = lookup(Vec3f(i/576+.5f, (i/24)%24+.5f, i%24+.5f)/24.f);
            std::cout << char('A'+value);
        }
        std::cout << std::endl;
    }
}"""]))
