"""Seeded inputs to the intermediate layer scheduling stages."""
import json
import random
import sys

count = int(sys.argv[2]) if len(sys.argv) > 2 else 3000

r = random.Random(int(sys.argv[1]))
pick = r.choice
def csv(values):
    return ",".join(map(str, values))

for i in range(count):
    heads = [1,2,4,1,2,5][i%6]
    n = r.randint(heads,8)
    ids = list(range(1,n+1))
    config = dict(nozzle_diameter=csv([0.4]*heads), min_layer_height=csv(pick([0.05,0.1,0.2]) for _ in range(heads)),
        filament_diameter=csv([1.75]*n), filament_map=csv(r.randint(1,heads) for _ in ids),
        filament_self_index=csv(r.sample(ids,n)), additional_cooling_fan_speed=csv(r.randrange(101) for _ in ids),
        filament_soluble=csv(r.randrange(2) for _ in ids), toolchange_ordering=pick(["default","cyclic"]),
        first_layer_print_sequence=csv(r.sample(ids,n)), enable_wrapping_detection=r.randrange(2),
        wrapping_detection_layers=r.randint(1,5), belt_printer=r.randrange(2), timelapse_type=r.randrange(2),
        enable_prime_tower=r.randrange(2), wipe_tower_filament=r.randrange(n+1))
    layers = []
    z=0
    for j in range(r.randrange(22)):
        z+=pick([40,80,120,160,200,320,700])
        kind=r.randrange(4)
        tools=r.sample([0]+ids,r.randint(1,n+1)) if kind else []
        layers.append([z/1000,bool(kind&1),bool(kind&2),tools])
        if r.randrange(5)==0:
            layers.append([(z+0.04)/1000,False,True,[pick(ids)]])
    r.shuffle(layers)
    ticks=sorted([[r.randint(0,z+300)/1000,r.randrange(6),pick(ids)] for _ in range(r.randrange(8))])
    q=dict(config={k:str(v) for k,v in config.items()},layers=layers,prime=bool(r.randrange(2)),bottom=0,
        max=pick([0.2,0.3,0.45]),ticks=ticks,mode=r.randrange(4),
        cycle=csv(pick(ids+["x","",0,-1," 1 ","3x","+2",99999999999]) for _ in range(15)))
    if i%3==0:
        q["order"]=r.sample(ids,r.randint(1,n))
    else:
        q["first"]=pick([2**32-1,r.randrange(n)])
    q["config"]["filament_is_support"]=csv((i >> j)&1 for j in range(n))
    q["reorder"]=bool(r.randrange(2))
    q["config"].update(filament_colour=";".join(["#ffffff"]*n),filament_map_mode="Manual",
        filament_printable=csv([31]*n),filament_volume_map=csv([0]*n),filament_type=";".join(["PLA"]*n),filament_density=csv([1.24]*n),
        flush_volumes_matrix=csv(r.randrange(250) for _ in range(n*n*heads)),prime_volume=str(r.randint(5,30)),
        purge_in_prime_tower=str(r.randrange(2)),single_extruder_multi_material=str(r.randrange(2)),
        prime_volume_mode=pick(["Default","Saving","Fast"]),flush_multiplier="0.85",flush_multiplier_fast="1.2",
        wipe_tower_type=pick(["type1","type2"]),toolchange_cyclic_order=q["cycle"],
        toolchange_cyclic_first_layer=str(r.randrange(2)),other_layers_print_sequence_nums="2",
        other_layers_print_sequence=csv([3,7]+r.sample(ids,n)+[5,9]+r.sample(ids,n)))
    # A range whose first matched row has no tools reaches front() on an empty vector.
    if any(not row[3] for row in layers):
        q["config"]["other_layers_print_sequence_nums"]="0"
    if n>=3 and r.randrange(2):
        comps=r.sample(ids[:-1],pick([2,min(n-1,3)]))
        q["config"].update(filament_is_mixed=csv([0]*(n-1)+[1]),
            filament_mixed_components=";"*(n-1)+csv(comps),
            filament_mixed_sublayer_ratios=";"*(n-1)+csv(r.randint(1,99) for _ in comps),
            filament_mixed_gradient=csv([0]*(n-1)+[r.randrange(2)]),
            filament_mixed_gradient_range=";"*(n-1)+pick(["0.2,0.8","0.9,0.15","","0.8,0.2,"," 0.7,0.3 of 1"]),
            enable_mixed_color_sublayer=str(r.randrange(2)))
    print(json.dumps(q,separators=(',',':')))
    if i % 30 == 1:
        q["bambu"] = True
        q["config"]["filament_map_mode"] = ["Manual", "Auto For Flush", "Auto For Match"][(i // 30) % 3]
        q["config"]["master_extruder_id"] = str(1 + (i // 30) % 2)
        print(json.dumps(q, separators=(',', ':')))
    if i%100==0:
        print(json.dumps(dict(sequential=bool(i%200),cube=[r.randint(4,20),r.randint(4,20),r.randint(1,3)],
            config=dict(wall_loops=str(r.randint(1,4)),layer_height=pick(["0.12","0.2","0.28"]),
                        timelapse_type=str(r.randrange(2)),wall_generator=pick(["classic","arachne"])),
            first=pick([0,2**32-1]),prime=bool(r.randrange(2))),separators=(',',':')))

r = random.Random(int(sys.argv[1]))
for i in range(count // 50):
    print(json.dumps(dict(cube=[r.randint(5, 20), r.randint(5, 20), 1], copies=r.randint(1, 4),
        config=dict(wall_loops=str(r.randint(1, 4)), wall_generator=r.choice(["classic", "arachne"]),
                    flush_into_objects=str(int(i % 5 != 0)), is_infill_first=str(i % 2),
                    filament_soluble=r.choice(["0,0,0", "0,0,1"]), filament_is_support="0,0,0"),
        tools=r.sample([0, 1, 2], 3), wipe=[[0, 1, r.choice([0, 1, 20, 100])], [1, 2, r.randint(1, 100)]],
        ensure=bool(i % 3)), separators=(',', ':')))

for i in range(count // 100):
    q = dict(cube=[10, 10, 1], config=dict(support_filament=str(i % 2),
             support_interface_filament=str(int(i % 3 == 1)), brim_width="2", brim_type="outer_only"),
             support=[[z, bool(r.randrange(2)), bool(r.randrange(2))] for z in (0.1, 0.2, 0.3, 0.6, 1.2)],
             first=0, prime=False, sequential=bool(i % 2))
    if i % 4 < 2:
        q["belt"] = [[-0.2, True], [-0.1, bool(i % 3)]]
    print(json.dumps(q, separators=(',', ':')))
