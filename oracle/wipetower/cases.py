import json
import random
import sys

count = int(sys.argv[2]) if len(sys.argv) > 2 else 3000

r = random.Random(int(sys.argv[1]))
pick = r.choice
for i in range(count):
    n = r.randint(2, 7)
    model, nozzles, semm = [
        ("Bambu Lab X1", 1, 0), ("Bambu Lab H2D", 2, 0), ("Bambu Lab H2C", 4, 0),
        ("Prusa MMU", 1, 1), ("IDEX", 2, 0), ("Tool changer", 5, 0)][i % 6]
    mixed = i % 11 == 0 and n > 2
    def series(count, options):
        return ",".join(str(pick(options)) for _ in range(count))
    cfg = dict(printer_model=model, wipe_tower_type=pick(["type1", "type2"]),
               wipe_tower_wall_type=pick(["rectangle", "cone", "rib"]),
               wipe_tower_cone_angle=r.randrange(90), wipe_tower_rib_width=r.randint(1, 15),
               wipe_tower_extra_rib_length=r.randrange(-2, 30), prime_tower_width=r.uniform(22, 80),
               prime_volume=r.uniform(10, 80), prime_volume_mode=pick(["Default", "Saving", "Fast"]),
               prime_tower_infill_gap=r.randint(70, 220), wipe_tower_extra_spacing=r.randint(70, 180),
               initial_layer_print_height=pick([0, 0.1, 0.2, 0.32]),
               prime_tower_brim_width=pick([-1, 0, r.uniform(0, 10)]),
               nozzle_diameter=series(nozzles, [0.2, 0.4, 0.5, 0.6, 0.8]),
               filament_change_length=series(n, [0, 1.1, 15, 20.4]),
               filament_diameter=series(n, [1.75, 2.85]), filament_map=series(n, [1, 2]),
               filament_prime_volume=series(n, [10.1, 15, 30, 48.6]),
               filament_adhesiveness_category=series(n, [0, 1, 2]),
               filament_is_mixed=",".join(str(int(mixed and j == n-1)) for j in range(n)),
               filament_mixed_components=";"*(n-1)+"1,2",
               enable_prime_tower=r.randrange(2), timelapse_type=r.randrange(2),
               enable_wrapping_detection=r.randrange(2), purge_in_prime_tower=r.randrange(2),
               single_extruder_multi_material=semm, flush_multiplier=series(nozzles, [0.6, 1, 1.3]),
               flush_volumes_matrix=series(n*n*(1 if i%7==0 else nozzles), [0, 12.34, 127, 230]),
               filament_minimal_purge_on_wipe_tower=series(n, [0, 10, 25.6]))
    obstacles = []
    for _ in range(r.randrange(5)):
        x, y, w, h = [r.randrange(120000000) for _ in range(4)]
        obstacles.append([[x,y],[x+w,y],[x+w,y+h],[x,y+h]])
    print(json.dumps(dict(large=i%4>=2,config={k:str(v) for k,v in cfg.items()}, mixed=mixed,
        instances=r.randint(1,3), by_object=bool(r.randrange(2)), ids=r.sample(range(n), r.randrange(n+1)),
        layer=pick([0,0.08,0.16,0.2,0.28]), height=pick([0,5,100,250,350,r.uniform(0,400)]),
        obstacles=obstacles, target=[r.randrange(-10000000,150000000) for _ in range(2)]),separators=(',',':')))
    if i % 11 == 0:
        cfg["flush_volumes_matrix"] = series(n*n*nozzles, [0, 12.34, 127, 230])
        cfg.update(printer_model="MMU" if semm else "Tool changer", wipe_tower_type="type2",
                   gcode_flavor=pick(["marlin", "marlin2", "klipper", "reprapfirmware"]),
                   enable_filament_ramming=r.randrange(2), filament_multitool_ramming=r.randrange(2),
                   filament_multitool_ramming_volume=pick([5, 20]), filament_multitool_ramming_flow=pick([5, 12]),
                   filament_ramming_parameters="120 100 4 6 8 10 12 15",
                   filament_loading_speed=28, filament_loading_speed_start=4, filament_unloading_speed=35,
                   filament_unloading_speed_start=75, filament_cooling_moves=r.randrange(4),
                   filament_cooling_initial_speed=2, filament_cooling_final_speed=4,
                   filament_stamping_distance=pick([0, 2, 6]), filament_stamping_loading_speed=12,
                   filament_toolchange_delay=pick([0, 0.05, 1.5]), high_current_on_filament_swap=r.randrange(2),
                   cooling_tube_retraction=30, cooling_tube_length=pick([0, 2, 10]),
                   parking_pos_retraction=pick([0, 45]), extra_loading_move=pick([0, 3]),
                   printer_notes=pick(["test", "PRINTER_MODEL_MK4 MMU"]) if semm else "test",
                   travel_speed=pick([60, 120, 180]), sparse_infill_speed=pick([0, 60, 90]),
                   initial_layer_speed=pick([0, 20, 30]), wipe_tower_max_purge_speed=pick([50, 80]),
                   wipe_tower_extra_flow=pick([90, 100, 110]), prime_tower_skip_points=r.randrange(2),
                   wait_for_temp_on_wipe_tower=r.randrange(2), wipe_tower_no_sparse_layers=r.randrange(2),
                   filament_max_volumetric_speed=series(n, [0, 3.5, 12, 20]),
                   nozzle_temperature_initial_layer=series(n, [210, 225, 250]),
                   printable_area=pick(["0x0,250x0,250x210,0x210","-10x-5,190x-5,190x195,-10x195",
                                        "100x0,71x71,0x100,-71x71,-100x0,-71x-71,0x-100,71x-71"]))
        print(json.dumps(dict(large=False,config={k:str(v) for k,v in cfg.items()},
                         tools=r.sample(range(n), r.randint(1,n)), prime_height=pick([0.12,0.2,0.28])),separators=(',',':')))
        if i % 55 == 0:
            cfg.update(enable_filament_ramming=r.randrange(2), filament_multitool_ramming=r.randrange(2),
                       wait_for_temp_on_wipe_tower=r.randrange(2), prime_tower_skip_points=r.randrange(2),
                       retraction_speed=32,retraction_length=pick([0,0.8,1.5]),filament_tower_ironing_area=pick([0,1,4]),
                       wipe_tower_x=pick([0,1,2,8,40,150,200]),wipe_tower_y=pick([0,20,70,195]),
                       wipe_tower_rotation_angle=pick([0,30,90,180]),nozzle_temperature=series(n,[0,210,230]),
                       wipe_tower_wall_type=pick(["rectangle","rib","cone"]), wipe_tower_fillet_wall=r.randrange(2), printer_notes="",
                       enable_tower_interface_features=r.randrange(2),
                       enable_tower_interface_cooldown_during_tower=r.randrange(2),
                       filament_tower_interface_print_temp=series(n,[-1,0,230,250]),nozzle_temperature_range_high=260,
                       filament_tower_interface_pre_extrusion_dist=pick([0,1,5]),filament_tower_interface_pre_extrusion_length=pick([0,2]),
                       filament_tower_interface_purge_volume=pick([0,10]), wipe_tower_sparse_layers_combination=r.randrange(2),
                       inner_wall_speed=60, wipe_tower_bridging=10, max_layer_height=0.45,
                       filament_type="PLA", filament_soluble=series(n,[0,0,1]), filament_is_support=series(n,[0,0,1]),
                       wipe_tower_filament=pick([0,0,r.randint(1,n)]), prime_tower_brim_width=pick([-1, 0, 1.2]),
                       nozzle_diameter=0.4, single_extruder_multi_material=r.randrange(2))
            plan = []
            tool = 0
            for j in range(r.randrange(7)):
                changes = []
                for _ in range(r.randrange(3)):
                    tool = (tool + 1) % n
                    changes.append([tool, pick([10, 25, 60, 100])])
                plan.append([pick([0.12, 0.18, 0.2]), changes])
            print(json.dumps(dict(large=False,config={k:str(v) for k,v in cfg.items()},
                             plan=plan),separators=(',',':')))

            if i % 330 == 0:
                # Exercise both mirrored infill regions, including a tall tower at 80 degrees.
                tall = i % 660 == 0
                cfg.update(wipe_tower_wall_type="cone", wipe_tower_cone_angle=80 if tall else 160,
                           wipe_tower_no_sparse_layers=0, wipe_tower_sparse_layers_combination=0,
                           wait_for_temp_on_wipe_tower=0, prime_tower_brim_width=0)
                plan = [[0.2, [[1, 5]]]] + [[0.2, []]] * (34 if tall else 7) + [[0.2, [[0, 5]]]]
                print(json.dumps(dict(large=False, config={k: str(v) for k, v in cfg.items()}, plan=plan)))

# WipeTower::generate_new, independently seeded so either family can grow.
r = random.Random(int(sys.argv[1]))
c = dict(
    printer_model="Bambu Lab X1", wipe_tower_type="type1", nozzle_diameter="0.4",
    filament_diameter="1.75,1.75", extruder_printable_height="250",
    filament_adhesiveness_category="0,0", filament_map="1,1", filament_type="PLA;PLA",
    filament_colour="#123456;#999999", filament_change_length="0,0", filament_change_length_nc="0,0",
    prime_tower_width="35", prime_tower_brim_width="0", prime_tower_infill_gap="100%",
    wipe_tower_fillet_wall="0", wipe_tower_wall_type="rectangle", prime_tower_skip_points="0",
    prime_tower_flat_ironing="0", enable_tower_interface_features="0", prime_tower_enable_framework="0",
    enable_wrapping_detection="0", timelapse_type="0", single_extruder_multi_material="1",
    initial_layer_speed="30", travel_speed="120", filament_max_volumetric_speed="12,12",
    wipe_tower_max_purge_speed="80", wipe_tower_no_sparse_layers="0",
    wipe_tower_sparse_layers_combination="0", gcode_flavor="marlin2", enable_arc_fitting="disabled",
)
for plan in ([], [[0.2, []]], [[0.2, [[1, 10, 15]]]], [[0.2, [[1, 10, 15]]], [0.2, []], [0.2, [[0, 20, 30]]]]):
    print(json.dumps(dict(large=False, config=c, bambu=plan)))
for case in range(count // 3):
    dual = case % 3 == 1
    c.update(wipe_tower_no_sparse_layers=str(int(case % 5 == 1)), max_layer_height="0.45",
             wipe_tower_sparse_layers_combination=str(int(case % 5 == 2)),
             timelapse_type=str(int(case % 5 == 3)), enable_wrapping_detection=str(int(case % 5 == 4)))
    c.update(printer_model=["Bambu Lab X1","Bambu Lab H2D","Bambu Lab H2C"][case % 3],
             filament_nozzle_map="1,2" if case % 3 else "1,1", filament_map="1,2" if dual else "1,1",
             nozzle_diameter="0.4,0.4" if dual else "0.4", extruder_printable_height="250,250" if dual else "250",
             single_extruder_multi_material="0" if dual else "1", physical_extruder_map="1,0" if dual else "0",
             filament_change_length="10,5", filament_change_length_nc="4,8",enable_pre_heating=str(case % 2),
             filament_pre_cooling_temperature_nc="175,180")
    c.update(
        wipe_tower_wall_type=r.choice(["rib", "rectangle"]), wipe_tower_fillet_wall=str(r.randrange(2)),
        wipe_tower_extra_rib_length=str(r.choice([0, 5, 15])), prime_tower_skip_points=str(r.randrange(2)),
        retraction_length=r.choice(["0", "0.8"]), retraction_speed="32", wipe_distance=r.choice(["0", "1", "5"]),
        prime_tower_flat_ironing=str(r.randrange(2)), filament_tower_ironing_area=r.choice(["0", "1", "4"]),
        prime_tower_infill_gap=r.choice(["100%", "125%", "150%"]), gcode_flavor=r.choice(["marlin2", "klipper"]),
        prime_tower_width=str(r.choice([30, 35, 60])), prime_tower_brim_width=str(r.choice([-1, 1, 3])),
        prime_tower_enable_framework=str(r.randrange(2)), initial_layer_speed=str(r.choice([20, 30, 45])),
        wipe_tower_max_purge_speed=str(r.choice([60, 80, 90])), filament_cooling_before_tower=r.choice(["0,0", "5,10"]),
    )
    plan = []
    tool = 0
    for j in range(r.randint(1, 6)):
        changes = []
        for k in range(r.choice([0, 1, 1, 2])):
            tool = 1 - tool
            changes.append([tool, r.choice([5, 10, 15, 20, 40, 80]), r.randint(20, 100)])
        plan.append([r.choice([0.16, 0.2, 0.25]), changes])
    print(json.dumps(dict(large=False, config=c, bambu=plan)))
