#!/usr/bin/env python3
"""Writes requests for replay.cpp and replay.rs with awkward values.

usage: cases.py defs.jsonl <reference>/src/libslic3r/PrintConfig.cpp > cases.jsonl

A value of a lone space is left out for numbers: the reference then prints
uninitialized memory.
"""
import os
import json, random, re, sys

defs = [json.loads(l) for l in open(sys.argv[1])]
defs = [d for d in defs if d.get("set") == "print"]
source = open(sys.argv[2]).read()
body = source[source.index("void PrintConfigDef::handle_legacy("):source.index("void PrintConfigDef::handle_legacy_composite")]
literals = sorted(set(re.findall(r'"([^"\n]*)"', body)))
rng = random.Random(int(os.environ.get("ORCA_SEED", 255)))
SCALARS = ["", " ", "0", "1", "-1", "2", "1.5", " 7 ", "3x", "x3", "50%", "12.5 %", "nil", "true", "True", "enabled", "1e3", "0x10",
           "nan", "inf", "99999999999", "1,2,3", "1;2", "a,b", "0x0,10x0,10x10", "1x2#3x4", "\"a;b\";c", "\"open", "a\\nb", "é\"\t", "nil,1", "1,nil,2"]
LISTS = [[], [""], ["1"], ["1", "2.5"], ["nil", "3"], ["10%", "4"], ["a;b", "c\"d", "e\\n"], ["1x2", "3x4"], [["1x2", "3x4"], ["5x6"]], ["1", 2], [1, 2], ["x"], ["true", "0"], ["0,1", "2"]]
docs = []
def case(**kv): docs.append(kv)
for d in defs:
    k = d["key"]
    enums = d.get("enum_values") or []
    for v in rng.sample(SCALARS, 7) + enums[:2] + ([enums[-1], ",".join(enums[:3]), enums[0].upper()] if enums else []): case(**{k: v})
    for v in rng.sample(LISTS, 4) + ([enums[:3], [enums[0], "bogus"]] if enums else []): case(**{k: v})
known = {d["key"] for d in defs}
# Each literal of the conversion code as a key and as a value.
for k in literals:
    for v in ["1", "0", "2", "-1", "50%", "none", "true"]: case(**{k: v})
    case(**{k: ["1", "2"]})
keyish = [k for k in literals if k in known or "_" in k]
values = [v for v in literals if v not in known]
for k in keyish:
    for v in values: case(**{k: v}) if re.search(r"type|pattern|direction|mode|order|angle|arc|loss|shell|template|shield|variant|wall|threshold|settings", k) else None
for v in ["wall_filament;layer_height", "\"wall_infill_order;support_material_angle\";\"is_ixex\"", ";;wall_filament", "wall_sequence;wall_sequence"]:
    case(different_settings_to_system=v); case(different_settings_to_system=v.split(";"))
for order in ["inner wall/outer wall/infill", "infill/inner wall/outer wall", "outer wall/inner wall/infill", "infill/outer wall/inner wall", "inner-outer-inner wall/infill"]:
    for diff in [None, [], ["wall_sequence;layer_height", "", ""], ["layer_height;wall_sequence", "x", "wall_sequence"], ["is_infill_first", ""]]:
        for name in ["project_settings", "other"]:
            d = {"name": name, "wall_infill_order": order, "filament_settings_id": ["a", "b"]}
            if diff is not None: d["different_settings_to_system"] = diff
            docs.append(d); docs.append({**d, "support_type": "hybrid(auto)"})
for t in ["48x48/PNG", "48x48/PNG, 300x300/qoi", "48x48", "x48", "48", "0x1", "1000x1", "1.5x2/JPG", "1x2/bad", "1x2//", "1x2/PNG/x", ",", " 1 x 2 ", "1x2x3", "300x300/BTT_TFT,1x1/colpic"]:
    case(thumbnails=t); case(thumbnails=t, thumbnails_format="QOI"); case(thumbnail_size=[t, "10x20"]); case(thumbnails=[t])
for n, off in [(1, 0), (4, 140), (4, 120), (9, 140), (2, 5), (0, 0)]:
    side = max(1, int(n ** .5)); m = ["0" if i // side == i % side else str(off) for i in range(n)]
    case(wiping_volumes_matrix=m); case(wiping_volumes_matrix=m, wiping_volumes_use_custom_matrix="1")
for idx, var in [(["1", "1", "2", "2"], ["Direct Drive Standard", "Direct Drive High Flow"] * 2), (["1", "2", "2"], ["a", "b", "c"]), (["2", "2", "2"], []), (["1", "2"], []), (["0"], []), (["1", "3", "3", "3"], ["a"])]:
    for vals in [["200"], ["200", "210"], ["200", "210", "220"], ["200", "nil"]]:
        case(filament_self_index=idx, filament_extruder_variant=var, nozzle_temperature=vals, filament_flow_ratio=vals, filament_retraction_length=vals)
for extra in [{"inherits": "p", "include": ["a"]}, {"include": "x"}, {"VERSION": "1", "version": "2"}, {"Name": "A"}, {"version": 1}, {"is_custom_defined": "1"}, {"layer_height": None}, {"layer_height": 0.2}, {"layer_height": {"a": 1}}, {"from": "user", "setting_id": "s", "filament_id": "f", "description": "d", "instantiation": "true", "renamed_from": "r", "url": "u", "type": "t"}]:
    docs.append(extra)
requests = [{"json": d, **({"save": True} if i % 3 == 0 else {}), **({"project": True} if i % 7 == 0 or "include" in d else {})} for i, d in enumerate(docs)]

LINES = ["layer_height = 0.3", "layer_height=0.4", " wall_loops =  5 ", "; comment", "# comment", "", "   ", "[section]", "[ layer_height ]", "[wall_loops", "[]", "no equals", "= 3", " = 3",
         "perimeter_extruder = 1", "unknown = 7", "gcode_comments = 1", "sparse_infill_density = 15%", "a = b = c", "machine_start_gcode = \"G28\\nG1 X=1\"", "thumbnails = 48x48/PNG, x", "layer_height = 0.5\r", "filament_type = PLA;ASA-Aero",
         "; layer_height = 0.6", ";wall_loops = 6", "\t; \tnozzle_diameter = 0.4,0.6", "; generated by OrcaSlicer 2.5.5", "generated by hand = 1", ";; sparse_infill_pattern = zig-zag"]
for i in range(1500):
    text = "".join(l + rng.choice(["\n", "\n", "\n", "\r\n", "\n\n"]) for l in rng.sample(LINES, rng.randrange(1, 9)))
    requests.append({"ini": text})
    # The reference never returns when the first character is not a blank, a semicolon or a line feed.
    requests.append({"commented": rng.choice([";", " ", "\n", "; "]) + text})

scalars = [d for d in defs if not d["key"].startswith("compatible") and d["type"] in (1, 2, 3, 8, 9) and "default" in d]
def gcode(head, start, count, end):
    ls = [head, "G1 X1", start]
    for d in rng.sample(scalars, count):
        v = d["default"] if not isinstance(d["default"], list) else ",".join(d["default"])
        ls.append(rng.choice(["; {} = {}", "; {} = {}", ";{}={}", ";  {}  =  {} \r"]).format(d["key"], v))
    ls += rng.sample(["; perimeter_extruder = 1", "; bogus = 1", "; = 3", ";= 3", "layer_height = 9", "; no pair", "; layer_height = x", "; machine_end_gcode = a=b\\nc"], 4) + [end]
    return "\n".join(ls) + rng.choice(["", "\n", "\nM30\n"])
for i in range(300):
    requests.append({"gcode": gcode(rng.choice(["; OrcaSlicer 2.5", "; generated by OrcaSlicer 2.5.5 on", "N12 ; OrcaSlicer", " \tn5\t; generated by OrcaSlicer", "; generated by OrcaSlicer"] * 3 + ["; generated by PrusaSlicer", "", "x; OrcaSlicer"]),
                                    rng.choice(["; CONFIG_BLOCK_START"] * 9 + ["; CONFIG_BLOCK", "; CONFIG_BLOCK_START x"]), rng.choice([20, 76, 77, 78, 79, 80, 81, 100, 200]), rng.choice(["; CONFIG_BLOCK_END"] * 9 + [";CONFIG_BLOCK_END"]))})

cli = [json.loads(l) for l in open(sys.argv[1])]
cli = [d for d in cli if d.get("set")]
VALUES = [v for v in SCALARS if v != " "] + ["yes", "on", "off", "no,1", "a.json;b.json"]
for d in cli:
    name = "--" + d["key"].replace("_", "-")
    for v in rng.sample(VALUES, 3):
        requests.append({"cli": [name, v, "file.stl"]}); requests.append({"cli": [f"{name}={v}", f"{name}={rng.choice(VALUES)}"]})
    if d["cli"] and d["cli"] != "~~~noCLI":
        for a in d["cli"].split("|"): requests.append({"cli": ["-" + a, "1", "--" + a, "2"]})
for args in [[], ["a.stl", "b.3mf"], ["--", "--layer-height", "x"], ["--layer-height"], ["--no-such", "1"], ["-"], ["--=3"], ["--layer-height=0.2", "a", "--wall-loops", "3", "--layer-height", "0.3"], ["--nozzle-diameter", "0.4", "--nozzle-diameter=0.6,0.8"], ["--slice", "0", "--arrange", "1", "--orient", "a.stl"]]:
    requests.append({"cli": args})
requests += [{"help": False}, {"help": True}]

numeric = {d["key"] for d in defs if d["type"] & 0x3fff in (1, 4, 5)}
seen = set()
for r in requests:
    if any(v in (" ", [" "]) for k, v in r.get("json", {}).items() if k in numeric): continue
    line = json.dumps(r, ensure_ascii=False)
    if line not in seen: seen.add(line); print(line)
