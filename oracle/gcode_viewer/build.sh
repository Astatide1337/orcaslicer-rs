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
cp oracle/gcode_viewer/main.cpp "$out/"
sed -e 's/agent.task=orcaslicer-rs/agent.task=gcode-viewer --memory=4g/' \
    -e 's|flags + \[|flags + ["-I../src/glad/include", |' \
    -e '/^link.insert/a link.extend(["src/libvgcode/Release/liblibvgcode.a", "src/glad/Release/libglad.a", "-ldl", "-lEGL"])' \
    oracle/reference_program.sh > "$out/compile.sh"
bash "$out/compile.sh" "$out/main.cpp" "$out/oracle"
