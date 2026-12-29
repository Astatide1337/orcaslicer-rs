#!/usr/bin/env bash
# Extract the processor overload only. The rest of the GUI wrapper needs wx.
set -euo pipefail
out=$(realpath -m "$1")
mkdir -p "$out"
gui=${ORCA_REFERENCE_BUILD:-"$HOME/.local/share/orcaslicer-rs/refbuild"}/src/slic3r/GUI
{
    sed -n '/^float FullyTransparentMaterialThreshold /p;/^float FULL_BLACK_THRESHOLD /p;/^Slic3r::ColorRGBA adjust_color_for_rendering(/,/^}/p' "$gui/3DScene.cpp"
    sed -n '/^namespace libvgcode {/,/^static void convert_lines_to_vertices/{ /^static void convert_lines_to_vertices/!p; }' "$gui/LibVGCode/LibVGCodeWrapper.cpp"
    echo '}'
} > "$out/wrapper.inc"
{
    echo 'namespace Slic3r { namespace GUI {'
    sed -n '/^struct FilePtr/,/^};/p;/^class ToolpathsObjExporter/,/^const float ToolpathsObjExporter/p' "$gui/GCodeViewer.cpp" |
        sed 's/const libvgcode::Viewer& /const libvgcode::ViewerImpl\& /'
    echo '}}'
} > "$out/obj.inc"
cp oracle/gcode_viewer/main.cpp "$out/"
export ORCA_AGENT_TASK=${ORCA_AGENT_TASK:-gcode-viewer}
sed -e 's|docker run --rm |docker run --rm --network none --memory=4g --cpus=2 |' \
    -e '/^units = /i flags.append("-I../src/glad/include")' \
    -e '/^subprocess.run(link/i link.extend(["src/libvgcode/Release/liblibvgcode.a", "src/glad/Release/libglad.a", "-ldl", "-lEGL"])' \
    oracle/reference_program.sh > "$out/compile.sh"
bash "$out/compile.sh" "$out/main.cpp" "$out/oracle"
