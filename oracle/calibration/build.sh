#!/usr/bin/env bash
# Extract the wx-free portions of the pinned Plater functions verbatim.
set -euo pipefail
out=$(realpath -m "$1")
mkdir -p "$out"
ref=$HOME/.local/share/orcaslicer-rs/reference
test "$(git -C "$ref" rev-parse HEAD)" = 3c88cf761ea11187b6b7fb48b2e0dd85ddf8a49a
plater=$ref/src/slic3r/GUI/Plater.cpp
calib_utils=$ref/src/slic3r/Utils/CalibUtils.cpp
sed -n '384,420p;1410,1422p' "$plater" >"$out/helpers.hpp"
{
    echo 'auto update_speed_parameter = [&](const std::string& key) {'
    echo 'auto &printer_config = c, &filament_config = c, &print_config = c;'
    echo 'auto extruder_nums=extruder_count;'
    sed -n '178,193p' "$calib_utils" | sed 's/extruder_types\[i\]/drive->get_at(i)/g; s/nozzle_volume_types\[i\]/volume->get_at(i)/g'
    echo '};'
    echo 'auto belt_calib_rotation_params=[&](double& angle_rad,Vec3d& axis) { const auto& printer_config=c;'
    sed -n '16777,16792p' "$plater"
    echo '}; double angle_rad=0; Vec3d axis; if (mode>=10 && params.test_model==0 && belt_calib_rotation_params(angle_rad,axis)) m.objects.front()->rotate(M_PI,Vec3d::UnitZ());'
    echo 'switch(params.mode) { case CalibMode::Calib_PA_Line: case CalibMode::Calib_PA_Tower: {'
    sed -n '/print_config->set_key_value("overhang_reverse"/,+3p' <(sed -n '16903,16941p' "$plater")
    echo 'if (params.mode == CalibMode::Calib_PA_Line) break;'
    sed -n '17208,17216p;17218,17230p;17240,17244p' "$plater" | sed 's/print_config\./print_config->/g'
    echo 'break; } case CalibMode::Calib_Temp_Tower: {'
    echo 'if (belt_temp && params.test_model) { auto *belt_printer_config=&c,*belt_print_config=&c,*belt_filament_config=&c; int plate_idx=0;'
    sed -n '17496,17511p;17513,17524p;17531,17539p;17541,17547p;17549,17558p' "$plater"
    echo 'break; } if (belt_temp) { belt_calib_rotation_params(angle_rad,axis); double belt_angle_rad=std::abs(angle_rad);'
    sed -n '17650,17653p;17657,17676p' "$plater"
    echo 'add_drc();'
    sed -n '17678,17731p' "$plater"
    echo 'break; }'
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
        auto extruder_nums=extruder_count; const auto &nozzle_volume_types=volume->values;
FLOW
    sed -n '207,229p' "$calib_utils" | sed 's/extruder_types\[i\]/drive->get_at(i)/g; s/nozzle_volume_types\[i\]/volume->get_at(i)/g'
    echo '};'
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
    echo 'break; } case CalibMode::Calib_PA_Pattern: {'
    sed -n '16923,16926p' "$plater"
    echo 'auto &print_config = c;'
    sed -n '16944,16946p;16951,16967p;16971,17026p;17028,17032p;17036,17040p' "$plater" | sed '/find_optimal_PA_speed(/a\            c,'
    echo 'const auto &full_config=c;'
    sed -n '17056,17064p;17073,17116p;17126,17130p;17136p' "$plater" | sed 's/cur_plate->get_origin()/Vec3d::Zero()/g'
    cat <<'PATTERN'
    auto &info = m.plates_custom_gcodes[0];
    for (auto *obj: m.objects) {
        // Optional moved-handle regression. The original five arguments keep the default placement.
        if (argc == 7 && std::string(argv[6]) == "--move-pattern")
            obj->translate_instances(Vec3d(7.,-4.,0.));
        if (argc == 7 && std::string(argv[6]) == "--edit-pattern") {
            c.set_deserialize_strict("initial_layer_speed", "22");
            c.set_deserialize_strict("wall_loops", "2");
            c.set_deserialize_strict("initial_layer_line_width", "120%");
            c.set_deserialize_strict("line_width", "0.65");
            obj->config.set_key_value("outer_wall_speed", new ConfigOptionFloatsNullable(1, 75.));
            obj->volumes.front()->config.set_key_value("outer_wall_speed", new ConfigOptionFloatsNullable(1, 65.));
        }
        auto next = pa_pattern.generate_custom_gcodes(c,is_bbl_machine,*obj,Vec3d::Zero());
        if (info.gcodes.empty()) info=std::move(next);
        else for(size_t i=0;i<info.gcodes.size();++i) info.gcodes[i].extra+=next.gcodes[i].extra;
    }
PATTERN
    echo 'break; } default: abort(); }'
    echo 'if (!belt_temp) [&](){'
    sed -n '16808,16812p;16814,16896p' "$plater"
    echo '}();'
} >"$out/setup.hpp"
cp oracle/calibration/main.cpp "$out/"
oracle/reference_program.sh "$out/main.cpp" "$out/original"
