"""Generate stepped roofs on a narrow base."""
import json
import random
import sys

rng = random.Random(int(sys.argv[1]))
extra = random.Random(int(sys.argv[1]) + 1024)
for i in range(int(sys.argv[2])):
    multi = rng.choice([True, False])
    config = dict(enable_support="1", support_style=rng.choice(["grid", "snug"]),
                  layer_height=rng.choice(["0.2", "0.16", "0.24"]),
                  support_on_build_plate_only=str(rng.randrange(2)),
                  independent_support_layer_height=str(rng.randrange(2)),
                  support_top_z_distance=rng.choice(["0", "0.2", "0.15"]),
                  raft_layers=str(rng.choice([0, 0, 1, 3])),
                  filament_diameter="1.75,1.75" if multi else "1.75")
    request = dict(config=config, h=rng.randint(10, 48)/10,
                          w=rng.randint(90, 180)/10, multi=multi, ledge=rng.choice([True, False]))
    if i % 4 == 1:
        request["modifier"] = extra.choice(["block", "enforce"])
        config["support_threshold_angle"] = str(extra.choice([0, 20, 60, 90]))
        config["support_expansion"] = extra.choice(["0", "0.1"])
    if multi and i % 4 == 2:
        config.update(support_filament="1", support_interface_filament="2",
                      support_interface_top_layers=extra.choice(["2", "3", "4"]),
                      support_interface_bottom_layers=extra.choice(["-1", "2", "3"]))
    if i % 4 == 3:
        config.update(support_angle=str(extra.randint(0, 179)),
                      support_ironing=str(extra.randrange(2)),
                      support_ironing_flow=extra.choice(["10%", "17%"]),
                      support_interface_pattern=extra.choice([
                          "auto", "grid", "rectilinear", "concentric",
                          "rectilinear_interlaced", "spiralinset"]),
                      support_base_pattern=extra.choice(["default", "honeycomb", "rectilinear"]),
                      support_interface_spacing=extra.choice(["0", "0.1", "0.3"]),
                      support_interface_top_layers=extra.choice(["0", "1", "3"]),
                      support_line_width=extra.choice(["0.4", "0.45", "110%"]),
                      raft_layers=extra.choice(["0", "2", "4", "5"]))
    if i % 11 == 4:
        request["paint"] = "4" if i % 2 else "8"
    if i % 13 == 6:
        request["bridge"] = True
        config["bridge_no_support"] = "1"
    if i % 7 == 2:
        config["support_interface_loop_pattern"] = "1"
    if i % 9 == 5:
        config["thick_bridges"] = "1"
    if i % 19 == 8:
        config["bed_exclude_volumes"] = "0..2;106x99,109x99,109x103,106x103"
    if i % 23 == 7:
        config.update(build_plate_tilt_x="5", build_plate_tilt_y="-4")
    request["tree"] = [0, 200000, 450000, 1600000, 800000][i % 5]
    if len(sys.argv) > 3:
        request["tree_generation"] = sys.argv[3]
        if i % 17 == 3:
            request["hole"] = True
        config.update(support_type="tree(auto)",
                      support_style=["default", "organic", "tree_slim", "tree_strong", "tree_hybrid"][i % 5],
                      tree_support_branch_diameter_organic=extra.choice(["2", "2.5", "3"]),
                      tree_support_branch_angle_organic=str(extra.randint(20, 50)),
                      tree_support_tip_diameter=extra.choice(["0.6", "0.8", "1"]),
                      tree_support_wall_count=str(extra.randrange(3)),
                      nozzle_diameter=extra.choice(["0.4", "0.5", "0.6"]))
        if sys.argv[3] in ("columns", "hybrid", "hybrid_raft"):
            request.update(ledge=False, w=extra.randint(205, 320) / 10)
            for key in ("modifier", "paint", "bridge"):
                request.pop(key, None)
            config.update(support_style="tree_hybrid", tree_support_branch_diameter_angle=str(extra.randint(1, 15)),
                          support_threshold_angle="30", support_interface_top_layers=str(extra.randint(0, 4)))
        if sys.argv[3] in ("hybrid", "hybrid_raft"):
            request["tree_generation"] = "full"
            config.update(raft_layers="0" if sys.argv[3] == "hybrid" else str(extra.randint(1,5)), support_ironing="0",
                          support_base_pattern="rectilinear", support_interface_pattern="auto")
        if sys.argv[3] in ("contacts", "branches"):
            if sys.argv[3] == "branches":
                request["tree_generation"] = "columns"
            config.update(support_style=["tree_slim", "tree_strong", "tree_hybrid"][i % 3],
                          tree_support_branch_distance=extra.choice(["2", "3", "4"]),
                          tree_support_branch_diameter=extra.choice(["1.6", "2", "2.5"]))
            request["w"] += extra.choice([0, 7])
        if sys.argv[3] in ("vertical", "vertical_paths", "vertical_organic"):
            request.update(tree_generation="contacts" if sys.argv[3] == "vertical" else "full", paint="4", face=4 + i % 8)
            config.update(support_type="tree(manual)", support_style="tree_slim")
        if sys.argv[3] == "vertical_organic":
            config["support_style"] = "organic"
        if sys.argv[3] in ("general", "lightning"):
            request["tree_generation"] = "full"
            config["support_style"] = ["tree_slim", "tree_strong", "tree_hybrid"][i % 3]
        if sys.argv[3] == "lightning":
            config["support_base_pattern"] = "lightning"
        if sys.argv[3] == "belt":
            request.update(tree_generation="full", belt=extra.choice([-1., -.5, .5, 1.]), axis=i % 2, shift=extra.choice([0., .5, 1.]))
        if sys.argv[3] == "organic":
            request["tree_generation"] = "full"
            config["support_style"] = "organic"
        if sys.argv[3] == "organic_settings":
            request["tree_generation"] = "full"
            config.update(support_style="organic", tree_support_angle_slow=str(extra.randint(10, 30)),
                          tree_support_branch_distance_organic=extra.choice(["1.5", "2", "3"]),
                          tree_support_top_rate=extra.choice(["20%", "30%", "50%"]),
                          tree_support_branch_diameter_angle=str(extra.randint(2, 12)))
        if sys.argv[3] == "roof":
            request.update(tree_generation="full", ledge=False, h=extra.choice([0.8, 1.0, 1.2]))
            for key in ("modifier", "paint", "bridge"):
                request.pop(key, None)
            config.update(support_style="organic", layer_height="0.2", support_top_z_distance="0.2",
                          raft_layers="0", support_interface_top_layers="4")
        if sys.argv[3] in ("raft", "tree_raft"):
            request.update(tree_generation="full", ledge=True)
            for key in ("modifier", "paint", "bridge"):
                request.pop(key, None)
            config.update(support_type="tree(manual)", support_style="organic",
                          raft_layers=str(extra.randint(1, 5)))
            if sys.argv[3] == "tree_raft":
                config["support_style"] = ["tree_slim", "tree_strong", "tree_hybrid"][i % 3]
    print(json.dumps(request))
