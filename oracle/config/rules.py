"""Seeded PrintConfig requests and combinations of shipped presets."""
import os
import json
import random
import sys
from pathlib import Path

rng = random.Random(int(os.environ.get("ORCA_SEED", 255)))
choice = rng.choice
rand = rng.randrange
root = Path(sys.argv[1]) / "resources/profiles/BBL"
standard = "Direct Drive Standard"
high = "Direct Drive High Flow"


def emit(action, values, **args):
    if action == "resize":
        values = dict(values, printer_extruder_id="1", printer_extruder_variant=standard)
    print(json.dumps(dict(action=action, values=values, **args), separators=(",", ":")))


def preset(group, name):
    path = root / group / (name + ".json")
    data = json.loads(path.read_text())
    if "inherits" in data and (path.parent / (data["inherits"] + ".json")).exists():
        return preset(group, data["inherits"]) | data
    return data


def vector(n):
    return ",".join(str(rand(1, 130)) for _ in range(n))


def process(names):
    return dict(print_extruder_id=",".join(str(i+1) for i in range(len(names))),
                print_extruder_variant=";".join(names), bridge_speed=vector(len(names)),
                enable_overhang_speed=",".join(str(rand(2)) for _ in names))


for model in ("A1", "H2D"):
    for material in ("PLA Basic", "PETG Basic"):
        profile = (preset("machine", f"Bambu Lab {model} 0.4 nozzle")
                   | preset("process", f"0.20mm Standard @BBL {model}")
                   | preset("filament", f"Bambu {material} @BBL {model}" + (" 0.4 nozzle" if model == "H2D" and material == "PETG Basic" else "")))
        values = {}
        for key in ("nozzle_diameter extruder_variant_list extruder_type nozzle_volume_type "
                    "skirt_loops skirt_height skirt_distance line_width initial_layer_line_width "
                    "layer_height wall_loops top_shell_layers bridge_speed filament_type "
                    "filament_diameter nozzle_temperature filament_flow_ratio print_sequence "
                    "extruder_clearance_radius extruder_offset").split():
            if key in profile:
                v = profile[key]
                sep = ";" if key in ("extruder_variant_list", "filament_type") else ","
                values[key] = sep.join(v) if isinstance(v, list) else v
        emit("inspect", values, id=0)
        emit("resize", values, n=2, m=3)
        emit("validate", values, cli=True)
        emit("normalize", values, used=2)

for i in range(128):
    names = [choice([standard, high]) for _ in range(rand(1, 5))]
    old = [choice([standard, high]) for _ in range(rand(1, 5))]
    values = process(old)
    new = process(names)
    emit("static", values, indices=[-1, 0, len(old)-1, 4])
    emit("metadata",dict(filament_self_index="1,2" if i%2 else "1,1,2",
                         filament_extruder_variant=standard, filament_is_mixed="0,1,1",
                         filament_retraction_length="nil,1", nozzle_temperature="200,220"), n=2, m=i%5+1)
    for action in ("single", "multi", "object", "base", "child"):
        if action == "base":
            values["machine_max_speed_x"] = vector(rand(1, 6))
            new["machine_max_speed_x"] = vector(rand(1, 6))
        # set_only_diff reads both members of each mapped pair without checking its length.
        if action == "child":
            new["machine_max_speed_x"] = vector(2 * len(names))
        emit(action, values, new=new, names=names, old=old, diff=list(values))
    printer = dict(nozzle_diameter="0.4,0.6", extruder_type="Direct Drive,Direct Drive",
                   nozzle_volume_type=choice(["Standard,High Flow", "Hybrid,High Flow"]),
                   extruder_variant_list=standard + "," + high + ";" + high,
                   filament_map=choice(["2,1", "1,2,1"]), filament_volume_map="1,0",
                   extruder_nozzle_stats="Standard#1|High Flow#1;High Flow#2")
    emit("printer", values, new=printer, names=names)
    for action in ("filaments", "slots"):
        emit(action, dict(filament_self_index="1,1,2", filament_extruder_variant=";".join(old),
                          nozzle_temperature=vector(rand(1, 5)), filament_retraction_length="nil,1,nil"),
             new=printer, names=names)
    emit("restore", dict(nozzle_diameter=vector(4)), new=dict(nozzle_diameter=vector(rand(1, 5))),
         indices=[rand(-1, 6) for _ in names], start=rand(5), len=rand(6))
    emit("resize", printer | dict(filament_diameter="1.75", machine_max_speed_x=vector(rand(1, 6))),
         n=rand(1, 5), m=rand(1, 5))
    emit("inspect", printer | dict(skirt_height="1", skirt_loops=str(rand(4)), draft_shield=choice(["disabled","enabled"]),
         skirt_distance="3.7", initial_layer_line_width=choice(["0","120%","0.42"]),
         filament_id=["GFS00","GFS01","Other"][i%3], filament_is_support=str(rand(2)), filament_type="PLA;PA",
         print_sequence="by object", extruder_clearance_radius="25"), id=rand(3))
    flags = dict(spiral_mode=str(rand(2)), extruder=str(rand(5)), resolution="0.0002",
                 filament_retract_when_changing_layer="nil,1,0", enable_prime_tower=str(rand(2)),
                 enable_wrapping_detection=str(rand(2)), independent_support_layer_height=str(rand(2)),
                 timelapse_type=str(rand(2)), filament_is_mixed=choice(["0","0,0,1"]))
    partial = {k:v for k,v in flags.items() if rand(4)}
    partial["print_sequence"] = choice(["by object", "by layer"])
    for action in ("normalize","stages"):
        emit(action, partial, objects=rand(4), used=rand(4))
    emit("sla", dict(relative_correction=vector(2), material_correction=vector(2), material_correction_y="7"))
    spec = choice(["", " ", "|", "0x0,1x1,2x2", "0x0,1x0,0x2", "points=1x0,0x0,0x2",
                   "0x0,1x0,1x1;..5|0x0,1x1,0x1;1..", "3..2;0x0,1x0,1x1","z..5;1x1"])
    mode = choice(["shared","toolhead_offset","per_extruder"])
    emit("bed",dict(bed_exclude_volume_mode=mode,nozzle_diameter="0.4,0.6",
                    extruder_offset="0x0,2.3x-0.5",printable_height="250",
                    bed_exclude_area="1x0,0x0,0x2"),text=spec,height=rand(10))
    components = choice(["1,2","0,2","1,1","1,2,3","-1,2","1,","2,1","a,2","1,,2","2,3"])
    ratios = choice(["1,2","1,1","0.1,0.9","-2,3","1","0,2","1,b",""])
    curve = choice(["0,0|1,1","0,0.8,,2|0.4,0.22|1,0.6,-2,nan","1,0|bad|0,1","bad","0,0.25"])
    colors = choice([["#0086D6","#EC008C"],["#123456","#aaee66"],["#0086D6","#EC008C","#F4EE2A"]])
    emit("mix", {}, text=curve, components=components, ratios=ratios, n=rand(1, 5),
         t=rand(1025)/1024, a=f"#{rand(1<<24):06x}", b=f"#{rand(1<<24):06x}",
         colors=colors, weights=[rand(20,81) for _ in colors])
    emit("validate",dict(spiral_mode=str(rand(2)), layer_height=choice(["-1","0.1","0"]),
         wall_loops=str(rand(-2,5)), nozzle_diameter=choice(["0.2,0.4","0.004","0.4"]),
         bridge_line_width=choice(["100%","0.8"]),bed_exclude_volume_mode=mode,bed_exclude_volumes=spec,
         filament_is_mixed=choice(["0,0,1","0","0,1"]),filament_mixed_components=";;"+components,
         filament_mixed_sublayer_ratios=";;"+ratios,filament_mixed_gradient="0,0,1",
         filament_mixed_gradient_range=";;0.2,0.8",filament_mixed_gradient_curve=";;"+curve),cli=bool(rand(2)))

for i in range(64):
    variants = [standard, high, standard]
    emit("device", dict(extruder_type="Direct Drive,Direct Drive", nozzle_diameter="0.4,0.6",
                        extruder_variant_list=standard + "," + high + ";" + standard,
                        printer_extruder_id=choice(["1","1,1,2"]), printer_extruder_variant=";".join(variants),
                        filament_map=choice(["2,1","1","1,2,1"])),
         a=dict(filament_dev_ams_drying_temperature=vector(rand(1,4))),
         b=dict(filament_dev_ams_drying_temperature=vector(rand(1,4))),
         ams=["2#1|1#3|2#4",""], stats=["Standard#1|High Flow#2|broken|High Flow#3","Bad#4"],
         variants=variants, ids=[1,1,2], variant=choice(variants+["Bowden TPU High Flow","unknown"]))
    emit("override", dict(retraction_length=vector(2), filament_retraction_length=choice(["nil,2","nil,nil","1,nil"])),
         old=dict(retraction_length=vector(2)), indices=[1,0], key="retraction_length")
    emit("validate",dict(sparse_infill_density="120%",filament_flow_ratio="-1,1",extruder_clearance_radius="0",
                         outer_wall_line_width="7",use_firmware_retraction="1",wipe="1,0",
                         gcode_flavor=choice(["klipper","teacup"]),enable_support="1",
                         initial_layer_print_height="0",nozzle_height="0",bridge_flow="0",enforce_support_layers="4",
                         spiral_mode="1",wall_loops=str(rand(-2,5)),bed_exclude_volume_mode="per_extruder",
                         extruder_bed_exclude_volumes="bad;"),cli=bool(rand(2)))
