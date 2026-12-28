"""Generate applied plates. Object entries hold dimensions, overrides and (x, y, radians) of each copy, or
(x, y, radians, nine numbers of a transform)."""

import json
import math
import random
import sys

r = random.Random(int(sys.argv[1]))
pick = r.choice
rand = r.randint
bit = lambda: pick("01")
widths = """line_width support_line_width inner_wall_line_width outer_wall_line_width
sparse_infill_line_width internal_solid_infill_line_width top_surface_line_width
skin_infill_line_width skeleton_infill_line_width bridge_line_width""".split()


def case(k):
    c = dict(layer_change_gcode="G92 E0", enable_prime_tower="0")
    bbl = False
    extra = {}
    a = [rand(6, 32), rand(6, 32), rand(2, 90), {}, [[30, 35, pick([0, 0.5, -1, 1.57])]]]
    b = [rand(6, 32), rand(6, 32), rand(2, 42), {}, [[rand(20, 115), rand(20, 115), pick([0, -0.5, 1])]]]
    objects = [a]
    if k == 40:
        c.update(
            is_imex="1",
            imex_parallel_mode="copy",
            imex_mode_names="copy",
            imex_mode_active_tools="0:P,1:C",
            imex_tools_per_gantry="1",
            filament_diameter="1.75,1.75",
            filament_colour="#FF0000;#00FF00",
        )
        if bit() == "1":
            c.update(nozzle_diameter="0.4,0.4", physical_extruder_map="0,0", outer_wall_filament_id="2")
        else:
            a[3]["extruder"] = "2"
    elif k in (41, 42):
        extra["tetra"] = True
        objects.append(b)
        a[4][0][2] = rand(-300, 300) / 100
        if k == 41:
            c.update(print_sequence="by object", extruder_clearance_radius=str(rand(4, 50)))
        else:
            c.update(bed_exclude_volumes="10..50;35x40,45x40,45x50,35x50")
    elif k == 35:
        c.update(
            gcode_flavor="marlin2",
            machine_max_junction_deviation="0.1",
            default_junction_deviation="0.5",
            default_acceleration="0",
        )
    elif k == 36:
        c.update(
            enable_prime_tower="1",
            filament_diameter="1.75,1.75",
            filament_colour="#FF0000;#00FF00",
            outer_wall_filament_id="2",
            wipe_tower_x="100",
            wipe_tower_y="100",
            wipe_tower_no_sparse_layers="0",
            raft_layers="2",
            support_top_z_distance="0.2",
        )
        b[3]["support_top_z_distance"] = "0"
        objects.append(b)
    elif k == 37:
        c.update(
            enable_prime_tower="1",
            timelapse_type="1",
            wipe_tower_x="100",
            wipe_tower_y="100",
            nozzle_diameter="0.4,0.4",
            extruder_printable_area="0x0,60x0,60x60,0x60#70x70,130x70,130x130,70x130",
        )
    elif k == 38:
        c.update(
            enable_prime_tower="1",
            timelapse_type="1",
            wipe_tower_x="100",
            wipe_tower_y="100",
            prime_tower_brim_width="-1",
            enable_wrapping_detection="1",
        )
        a[2] = rand(55, 95)
        c[pick(["bed_exclude_area", "wrapping_exclude_area"])] = "94x100,99x100,99x111,94x111"
    elif k == 39:
        c.update(
            is_imex="1",
            imex_parallel_mode="copy",
            imex_mode_names="copy",
            imex_mode_active_tools=pick(["0:P,1:S,2:C", "2:P,3:S,0:C", "0:P,2:C"]),
            imex_tools_per_gantry="2",
            physical_extruder_map="0,1,2",
            nozzle_diameter="0.4,0.4,0.4",
            filament_diameter="1.75,1.75,1.75",
            filament_colour="#FF0000;#00FF00;#0000FF",
            outer_wall_filament_id="3",
        )
    elif k == 25:
        c.update(
            print_sequence="by object",
            skirt_type="perobject",
            skirt_distance=str(rand(2, 20)),
            skirt_loops="3",
            extruder_clearance_height_to_lid="100",
            extruder_clearance_height_to_rod="100",
        )
        objects.append(b)
    elif k == 26:
        c.update(
            is_imex="1",
            imex_parallel_mode="copy",
            imex_mode_names="copy",
            imex_mode_active_tools=pick(["0:P,1:C", "1:P,0:C", "0:C", "0:P,1:S,2:C", "1:P,2:S,3:C"]),
            imex_tools_per_gantry=pick(["1", "2"]),
            physical_extruder_map=pick(["0,0", "0,1", "1,2"]),
        )
        if bit() == "1":
            c.update(
                filament_diameter="1.75,1.75", filament_colour="#FF0000;#00FF00", outer_wall_filament_id="2"
            )
    elif k == 27:
        c.update(
            bed_exclude_volumes="2..60;20x20,55x20,55x55,20x55", print_sequence=pick(["by layer", "by object"])
        )
        objects.append(b)
        bbl = bool(rand(0, 1))
    elif k == 28:
        c.update(enable_support="1", support_type="tree(auto)")
        a.append([0, 0.2, 1, 0.2, a[2], 0.1])
    elif k == 29:
        c.update(
            wall_loops="0",
            top_shell_layers="0",
            bottom_shell_layers="0",
            sparse_infill_density="0%",
            brim_type="no_brim",
        )
        a[3]["extruder"] = "0"
        if bit() == "1":
            objects = []
    elif k == 30:
        extra["enforcer"] = True
    elif k == 31:
        c.update(
            filament_diameter="1.75,1.75",
            filament_colour="#FF0000;#00FF00",
            outer_wall_filament_id="2",
            filament_is_mixed="0,1",
            filament_mixed_gradient="0,1",
            enable_prime_tower="1",
            wipe_tower_filament="2",
            wipe_tower_no_sparse_layers="0",
            wipe_tower_x="100",
            wipe_tower_y="100",
        )
        if bit() == "1":
            c.update(is_imex="1", imex_parallel_mode="copy")
    elif k == 32:
        c.update(
            enable_prime_tower="1",
            filament_diameter="1.75,1.75",
            filament_colour="#FF0000;#00FF00",
            outer_wall_filament_id="2",
            wipe_tower_x="100",
            wipe_tower_y="100",
            wipe_tower_no_sparse_layers="0",
        )
        objects.append(b)
        a.append([0, 0.2, 1, 0.2, a[2], 0.1])
    elif k == 33:
        extra["belt"] = True
        c.update(
            enable_belt_purge_tower="1",
            print_sequence=pick(["by object", "by layer"]),
            filament_diameter="1.75,1.75",
            filament_colour="#FF0000;#00FF00",
            outer_wall_filament_id="2",
            belt_purge_tower_object=bit(),
        )
        b[4] = [[130, 150, 0]]
        objects.append(b)
    elif k == 34:
        c.update(
            enable_prime_tower="1",
            filament_diameter="1.75,1.75",
            filament_colour="#FF0000;#00FF00",
            outer_wall_filament_id="2",
            wipe_tower_x="85",
            wipe_tower_y="45",
            wipe_tower_no_sparse_layers="1",
            wipe_tower_rotation_angle=str(rand(0, 180)),
            wipe_tower_wall_type=pick(["rectangle", "rib", "cone"]),
            wipe_tower_type=pick(["type1", "type2"]),
            prime_tower_width=str(rand(30, 60)),
        )
    elif k in (0, 1, 2, 3):
        c.update(
            print_sequence="by object",
            extruder_clearance_radius=str(rand(5, 45)),
            extruder_clearance_height_to_lid=str(rand(20, 75)),
            extruder_clearance_height_to_rod=str(rand(5, 32)),
            nozzle_height=str(rand(3, 15)),
        )
        if k == 1:
            a[4].extend([[rand(15, 125), rand(10, 70), a[4][0][2]] for _ in range(rand(1, 3))])
        else:
            objects.append(b)
        if k == 2:
            c[pick(["timelapse_type", "enable_wrapping_detection", "spiral_mode"])] = "1"
    elif k == 4:
        objects.append(b)
        c.update(spiral_mode=bit(), enable_wrapping_detection=bit())
        if bit() == "1":
            c[pick(["bed_exclude_area", "wrapping_exclude_area"])] = "25x25,50x25,50x50,25x50"
    elif k == 5:
        c.update(
            precise_z_height=bit(),
            printable_height=str(a[2] + pick([-1, -0.05, 0, 1])),
            layer_height=pick(["0.15", "0.24", "0.27"]),
            filament_shrinkage_compensation_z=pick(["99%", "100%"]),
        )
    elif k in (6, 7, 8, 9, 10, 11):
        c.update(
            filament_diameter="1.75,1.75",
            filament_colour="#FF0000;#00FF00",
            filament_type="PLA;ABS",
            nozzle_temperature="205,210",
        )
        if k == 6 or bit() == "1":
            c["outer_wall_filament_id"] = "2"
        else:
            b[3]["extruder"] = "2"
            objects.append(b)
        if k in (6, 7):
            extra["mix"] = bool(rand(0, 1))
            c.update(
                spiral_mode=bit(),
                print_sequence=pick(["by object", "by layer"]),
                nozzle_temperature=pick(["205,260", "205,210", "215,215"]),
                nozzle_temperature_range_low=pick(["190,190", "0,0", "190,250"]),
                nozzle_temperature_range_high=pick(["240,240", "0,0"]),
                filament_shrink=pick(["100%,99%", "100%,100%"]),
            )
        else:
            c.update(
                enable_prime_tower="1",
                wipe_tower_x=str(pick([0, 25, 85, 190])),
                wipe_tower_y=str(rand(12, 80)),
                wipe_tower_no_sparse_layers=bit(),
                precise_z_height=bit(),
                prime_tower_brim_width=pick(["0", "2", "-1"]),
            )
            if k == 8:
                c.update(
                    ooze_prevention=bit(),
                    single_extruder_multi_material=bit(),
                    use_relative_e_distances=bit(),
                    filament_diameter=pick(["1.75,2.85", "1.75,1.75"]),
                )
            if k == 9:
                b[3][pick(["layer_height", "raft_layers", "support_top_z_distance"])] = "1"
                if "layer_height" in b[3]:
                    b[3]["layer_height"] = "0.3"
            if k == 10:
                c[pick(["bed_exclude_area", "wrapping_exclude_area"])] = "85x35,115x35,115x55,85x55"
                c["enable_wrapping_detection"] = "1"
    elif k in (12, 13, 14):
        key = pick(widths)
        c[key] = pick(["0.1", "3", "50%", "0", "120%", "0.5"])
        c.update(
            enable_support="1",
            sparse_infill_pattern="lockedzag",
            thick_bridges=bit(),
            thick_internal_bridges=bit(),
        )
    elif k == 15:
        c.update(
            layer_height=pick(["0.2", "0.41", "0.33"]),
            initial_layer_print_height=pick(["0.2", "0.5"]),
            nozzle_diameter=pick(["0.25", "0.4", "0.6"]),
            raft_layers=pick(["0", "1", "2"]),
        )
    elif k in (16, 17):
        c.update(
            enable_support="1",
            support_type=pick(["normal(auto)", "tree(auto)", "tree(manual)"]),
            support_base_pattern=pick(["hollow", "lightning", "default", "rectilinear"]),
            tree_support_wall_count=str(rand(1, 3)),
            tree_support_tip_diameter=pick(["0.2", "1", "2"]),
            tree_support_branch_diameter_organic=pick(["0.6", "1", "3"]),
        )
    elif k == 18:
        c.update(
            use_relative_e_distances=bit(), layer_change_gcode="", gcode_flavor=pick(["marlin", "klipper"])
        )
        c[pick(["before_layer_change_gcode", "layer_change_gcode"])] = pick(
            ["G92 E0", "G92e.0", "g92 E0.0", "G92 E01", ";foo\\nG92E0 ; reset", "G92 E00", "G92 E0."]
        )
    elif k == 19:
        c.update(support_multi_bed_types="1", curr_bed_type="Cool Plate", cool_plate_temp="0")
        bbl = bool(rand(0, 1))
    elif k == 20:
        extra["belt"] = bool(rand(0, 1))
        c.update(
            belt_slice_rotation="x",
            belt_slice_rotation_angle=pick(["0", "45", "88"]),
            brim_type=pick(["leading_edge_only", "auto_brim", "outer_only"]),
            brim_width="3",
            leading_brim_length="4",
            brim_object_gap="0.2",
            spiral_mode=bit(),
        )
        if bit() == "1":
            objects.append(b)
        if rand(0, 3) == 0:
            c.update(raft_layers=bit(), draft_shield="enabled")
    elif k == 21:
        c.update(
            filament_flow_ratio=pick(["0", "1"]),
            enable_pressure_advance="1",
            adaptive_pressure_advance="1",
            adaptive_pressure_advance_model=pick(["", "0,0,0", "5,6"]),
        )
    elif k == 22:
        c.update(default_jerk=pick(["1", "5", "40"]), outer_wall_jerk=pick(["1", "5"]), machine_max_jerk_x="10")
    elif k == 23:
        c.update(
            gcode_flavor="marlin2",
            default_junction_deviation="0.8",
            machine_max_junction_deviation="0.1",
            machine_max_acceleration_extruding="500",
            default_acceleration=pick(["100", "800"]),
            travel_acceleration=pick(["100", "2000"]),
            machine_max_acceleration_travel="1000",
        )
    else:
        c.update(
            precise_outer_wall=bit(),
            wall_sequence="outer wall/inner wall",
            seam_slope_type=pick(["external", "all", "none"]),
        )
        a[4].append([rand(10, 60), rand(10, 60), pick([0, 0.5])])
    return dict(config=c, objects=objects, bbl=bbl, **extra)


def skewed(q):
    """Gives some copies a skewed, scaled or mirrored transform instead of a turn."""
    for o in q["objects"]:
        for copy in o[4]:
            if more.random() < 0.3:
                turn, lean = more.uniform(-3, 3), more.choice([0, 0.2, 1])
                x, y, z = (more.choice([1, 1, -1]) * more.uniform(0.6, 1.4) for _ in range(3))
                c, s = math.cos(turn), math.sin(turn)
                copy += [c * x, c * lean - s * y, 0, s * x, s * lean + c * y, 0, 0, 0, z]
    return q


more = random.Random(f"skewed {sys.argv[1]}")
for i in range(int(sys.argv[2])):
    q = case(i % 43)
    print(json.dumps(skewed(q) if more.random() < 0.3 else q, separators=(",", ":")))
