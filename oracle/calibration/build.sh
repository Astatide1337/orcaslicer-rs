#!/usr/bin/env bash
# Extract the wx-free portions of the pinned Plater functions verbatim.
set -euo pipefail
out=$(realpath -m "$1")
mkdir -p "$out"
ref=$HOME/.local/share/orcaslicer-rs/reference
test "$(git -C "$ref" rev-parse HEAD)" = 3c88cf761ea11187b6b7fb48b2e0dd85ddf8a49a
plater=$ref/src/slic3r/GUI/Plater.cpp
sed -n '384,420p;1410,1422p' "$plater" >"$out/helpers.hpp"
{
    echo 'switch(params.mode) { case CalibMode::Calib_PA_Line: case CalibMode::Calib_PA_Tower: {'
    sed -n '/print_config->set_key_value("overhang_reverse"/,+3p' <(sed -n '16903,16941p' "$plater")
    echo 'if (params.mode == CalibMode::Calib_PA_Line) break;'
    sed -n '17208,17216p;17218,17230p;17240,17244p' "$plater" | sed 's/print_config\./print_config->/g'
    echo 'break; } case CalibMode::Calib_Temp_Tower: {'
    sed -n '17449,17451p;17571,17624p;17626,17630p' "$plater"
    echo 'break; } case CalibMode::Calib_Vol_speed_Tower: {'
    sed -n '17754,17796p;17805,17810p;17814,17818p' "$plater"
    echo 'params = new_params; break; } case CalibMode::Calib_Retraction_tower: {'
    sed -n '17837,17872p;17875,17880p' "$plater"
    echo 'break; } case CalibMode::Calib_VFA_Tower: {'
    sed -n '17899,17955p;17965,17966p' "$plater"
    echo 'params = calib_params; break; } case CalibMode::Calib_Input_shaping_freq: {'
    sed -n '17985,18027p' "$plater"
    echo 'break; } case CalibMode::Calib_Input_shaping_damp: {'
    sed -n '18053,18094p' "$plater"
    echo 'break; } case CalibMode::Calib_Cornering: {'
    sed -n '18123,18162p' "$plater"
    echo 'break; } case CalibMode::Calib_Flow_Rate: {'
    cat <<'FLOW'
    auto& objects = m.objects;
    bool linear = params.test_model >= 2;
    int pass = 1 + params.test_model % 2;
    auto pattern = params.nozzle_based_resize ? ipArchimedeanChords : ipMonotonic;
    auto generate_max_speed_parameter_value = [&](const std::string &key, float line_width, float layer_height, bool linear, int pass) {
        auto &printer_config = c, &filament_config = c, &print_config = c;
        int index = 0;
FLOW
    sed -n '207,209p;217,220p;223,224p' "$ref/src/slic3r/Utils/CalibUtils.cpp"
    echo 'return std::vector<double>{speed_value}; };'
    sed -n '17278p;17282,17289p;17296p' "$plater"
    cat <<'FLOW'
    const auto pivot = m.bounding_box_exact().center();
    const double xy = xyScale > 1.2 ? xyScale : 1.;
    const auto scale = Geometry::translation_transform(pivot) * Geometry::scale_transform(Vec3d(xy,xy,zscale)) * Geometry::translation_transform(-pivot);
    for (auto *obj : objects) {
        for (auto *i : obj->instances)
            i->set_transformation(Geometry::Transformation(scale * i->get_matrix()));
        obj->invalidate_bounding_box();
    }
FLOW
    sed -n '17305,17383p' "$plater"
    echo 'printer_config->set_key_value("resonance_avoidance",new ConfigOptionBool(false));'
    echo 'break; } default: abort(); }'
} >"$out/setup.hpp"
cp oracle/calibration/main.cpp "$out/"
oracle/reference_program.sh "$out/main.cpp" "$out/original"
