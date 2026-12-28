"""whole.py SEED COUNT TYPE generates complete requests from inherited system profiles."""
import json
import random
import sys
from pathlib import Path

rng = random.Random(int(sys.argv[1]))
pick = rng.choice
kind = int(sys.argv[3])
root = Path.home() / ".local/share/orcaslicer-rs/reference/resources/profiles"


def profiles(group, keys):
    result = []
    for vendor in sorted(root.iterdir()):
        items = {}
        for path in sorted((vendor / group).rglob("*.json")):
            try:
                item = json.loads(path.read_text())
            except (UnicodeError, ValueError):
                continue
            if isinstance(item, dict) and "name" in item:
                items[item["name"]] = item
        for name, item in items.items():
            if item.get("instantiation") != "true":
                continue
            values, seen = {}, set()
            while name in items and name not in seen:
                seen.add(name)
                item = items[name]
                for key in keys:
                    v = item.get(key)
                    if isinstance(v, list):
                        v = v[0] if v else None
                    if v is not None and v != "nil":
                        values.setdefault(key, v)
                name = item.get("inherits")
            if values:
                result.append(values)
    return result


machines = profiles("machine", ["travel_speed", "retraction_speed", "retraction_length", "wipe_distance"])
processes = profiles("process", ["initial_layer_speed", "inner_wall_speed", "sparse_infill_speed", "travel_acceleration", "default_acceleration", "initial_layer_acceleration"])
materials = profiles("filament", ["filament_type", "filament_max_volumetric_speed", "nozzle_temperature", "nozzle_temperature_initial_layer"])
flavors = "marlin marlin2 klipper reprapfirmware reprap repetier teacup makerware sailfish smoothie mach3 machinekit no-extrusion".split()


def series(options, count):
    return ",".join(str(pick(options)) for _ in range(count))


for case in range(int(sys.argv[2])):
    n = rng.randint(2, 6)
    tools = rng.sample(range(n), n)
    multi = kind == 2 and case % 2
    heads = n if multi else 1
    fil = [pick(materials) for _ in tools]
    c = pick(machines) | pick(processes)
    for key, default in zip(["filament_type", "filament_max_volumetric_speed", "nozzle_temperature", "nozzle_temperature_initial_layer"], ["PLA", 12, 220, 215]):
        c[key] = (";" if key == "filament_type" else ",").join(str(v.get(key, default)) for v in fil)
    if case % 4 == 1:
        c["filament_type"] = ";".join(["PLA"] * n)
    if multi:
        for key in ("travel_speed", "initial_layer_speed", "inner_wall_speed", "sparse_infill_speed"):
            c[key] = series([30, 45, 100, 130], n)
    c.update(printer_model="MMU" if kind == 2 else "Bambu Lab X1", wipe_tower_type="type"+str(kind),
             filament_colour=";".join(["#123456"] * n), filament_diameter=series([1.75], n),
             filament_map=",".join(str(i % heads + 1) for i in range(n)),
             filament_adhesiveness_category=series([0], n), nozzle_diameter=series([0.4], heads),
             max_layer_height=series([0, 0.32, 0.45], heads), extruder_printable_height=series([250], heads),
             single_extruder_multi_material=int(not multi), flush_volumes_matrix=series([0, 20, 60, 125], n*n),
             purge_in_prime_tower=rng.randrange(2), prime_volume=pick([10, 20, 35]),
             gcode_flavor=pick(flavors), printable_area="0x0,250x0,250x210,0x210",
             wipe_tower_wall_type=pick(["rectangle", "rib", "cone"]), wipe_tower_cone_angle=pick([0, 30, 80]),
             wipe_tower_rib_width=pick([2, 5, 10]), wipe_tower_extra_rib_length=pick([0, 5, 10]),
             wipe_tower_fillet_wall=rng.randrange(2), prime_tower_width=pick([30, 35, 60]),
             prime_tower_brim_width=pick([-1, 0, 1]), wipe_tower_extra_spacing=pick([90, 100, 120]),
             wipe_tower_extra_flow=pick([90, 100, 110]), wipe_tower_bridging=pick([5, 10]),
             wipe_tower_max_purge_speed=pick([60, 80]), prime_tower_skip_points=rng.randrange(2),
             wipe_tower_x=pick([1, 20, 100]), wipe_tower_y=pick([1, 50]), wipe_tower_rotation_angle=pick([0, 90, 180]),
             wipe_tower_no_sparse_layers=int(case % 3 == 0), wipe_tower_sparse_layers_combination=int(case % 3 == 1),
             timelapse_type=int(case % 9 == 5), enable_wrapping_detection=int(case % 11 == 3),
             filament_minimal_purge_on_wipe_tower=series([0, 5, 15], n), wipe_tower_filament=pick([0, 0, tools[0]+1]),
             filament_soluble=series([0, 0, 1], n), filament_is_support=series([0, 0, 1], n),
             filament_ramming_parameters="120 100 4 6 8 10 12 15", enable_filament_ramming=rng.randrange(2),
             filament_multitool_ramming=series([0, 1], n), filament_multitool_ramming_volume=pick([5, 20]),
             filament_multitool_ramming_flow=pick([5, 12]), high_current_on_filament_swap=rng.randrange(2),
             filament_loading_speed=28, filament_loading_speed_start=4, filament_unloading_speed=35,
             filament_unloading_speed_start=75, filament_cooling_moves=rng.randrange(4),
             filament_cooling_initial_speed=2, filament_cooling_final_speed=4, filament_toolchange_delay=pick([0, 1]),
             cooling_tube_retraction=30, cooling_tube_length=pick([0, 10]), parking_pos_retraction=pick([0, 45]),
             extra_loading_move=pick([0, 3]), wait_for_temp_on_wipe_tower=rng.randrange(2),
             enable_tower_interface_features=rng.randrange(2), enable_tower_interface_cooldown_during_tower=rng.randrange(2),
             filament_tower_interface_print_temp=series([0, 230, 250], n),
             filament_tower_interface_pre_extrusion_dist=pick([0, 2]), filament_tower_interface_pre_extrusion_length=pick([0, 2]),
             filament_tower_interface_purge_volume=pick([0, 10]), filament_tower_ironing_area=pick([0, 1, 4]),
             prime_tower_flat_ironing=rng.randrange(2), prime_tower_infill_gap=pick(["100%", "125%"]),
             prime_tower_enable_framework=rng.randrange(2), enable_arc_fitting="disabled")
    if kind == 2:
        c.update(printer_notes=pick(["", "PRINTER_MODEL_MK4 MMU"]) if not multi else "",
                 filament_stamping_distance=pick([0, 2, 6]), filament_stamping_loading_speed=pick([10, 15]),
                 filament_cooling_moves=series([0, 1, 3], n), filament_loading_speed=series([24, 28, 30], n),
                 filament_unloading_speed=series([30, 35, 50], n), filament_toolchange_delay=series([0, 0.05, 1.5], n),
                 filament_ramming_parameters=";".join(pick(["120 100 4 6 8 10 12 15", "110 90 8 12 15"]) for _ in tools),
                 filament_tower_interface_print_temp=series([-1, 0, 230, 250], n), nozzle_temperature_range_high=260,
                 enable_arc_fitting=pick(["enabled", "disabled"]))
    if kind == 1:
        c.update(enable_arc_fitting=pick(["enabled", "disabled"]), first_layer_flow_ratio=pick([0.9, 1, 1.05]),
                 set_other_flow_ratios=rng.randrange(2), initial_layer_travel_acceleration=pick(["50%", "500", "0"]))
        if case % 4 in (1, 2):
            dual = case % 4 == 1
            mapping = ",".join(str(i % 2 + 1) for i in range(n))
            c.update(filament_nozzle_map=mapping, filament_map=mapping if dual else c["filament_map"],
                     nozzle_diameter="0.4,0.4" if dual else "0.4", extruder_printable_height="250,250",
                     filament_change_length=series([4, 10], n), filament_change_length_nc=series([4, 10], n),
                     filament_ramming_travel_time=pick([0, 0.2, 1]), filament_ramming_travel_time_nc=pick([0, 0.2, 1]))
        if case % 4 in (0, 3):
            c.update(filament_adhesiveness_category=series([0, 1, 2], n))
        if case % 5 == 0:
            c.update(filament_type=";".join(["PETG"]*n), has_filament_switcher=1)
    # Vary dimensions independently so the layer/filament sequences stay reproducible.
    settings = random.Random(int(sys.argv[1]) * 100000 + case)
    diameter = settings.choice(["0.4", "0.4", "0.6", "0.8"])
    c["nozzle_diameter"] = c["nozzle_diameter"].replace("0.4", diameter)
    if kind == 1:
        c.update(machine_max_acceleration_extruding=settings.choice([0, 1000, 8000]),
                 accel_to_decel_enable=settings.randrange(2), accel_to_decel_factor=settings.choice([30, 50, 65]),
                 filament_cooling_before_tower=settings.choice([0, 5, 10]))
        if "filament_nozzle_map" in c:
            c.update(enable_pre_heating=settings.randrange(2), filament_pre_cooling_temperature=180,
                     filament_pre_cooling_temperature_nc=180, hotend_cooling_rate="3,5",
                     filament_ramming_volumetric_speed=settings.choice([3, 8, 15]),
                     filament_ramming_volumetric_speed_nc=settings.choice([4, 12]))
        elif settings.randrange(3) == 0:
            # Most printers leave this at 0, which ends the wall and the fill of the last layer early.
            c.update(extruder_printable_height=settings.choice(["0", "0.5"]))
    tool = tools[-1] if kind == 2 else tools[0]
    z, layers = pick([0, 0, 0.3]), []
    for i in range(rng.randint(2, 6)):
        h = pick([0.12, 0.16, 0.2, 0.25])
        z = round(z+h, 5)
        row = []
        layers.append([z, h, tool, row])
        targets = [x for x in tools if x != tool]
        for new in rng.sample(targets, min(len(targets), pick([0, 0, 1, 2]) if i else pick([0, 1]))):
            row.append([tool, new, pick([10, 20, 35]), 5, rng.randint(10, 80)])
            tool = new
    if not any(l[3] for l in layers):
        layers[-1][3].append([tool, (tool+1) % n, 20, 10, 30])
    if case % 7 == 0:
        layers[0][3].insert(0, [layers[0][2], layers[0][2], 90, 90, 90])
    reaches = bool(case % 3)
    print(json.dumps(dict(config={k: str(v) for k, v in c.items()}, large=False, whole=layers,
                          tools=tools, first=tools[0], used=sorted(tools), prime_height=pick([0.12, 0.2, 0.25]),
                          reaches=reaches, top=z if reaches else z+1, height=pick([0.16, 0.2, 0.24]), tpu=bool(case % 4 == 1)), separators=(",", ":")))
