"""Generate stepped roofs on a narrow base."""
import json
import random
import sys

rng = random.Random(int(sys.argv[1]))
for i in range(int(sys.argv[2])):
    multi = rng.choice([True, False])
    config = dict(enable_support="1", support_style=rng.choice(["grid", "snug"]),
                  layer_height=rng.choice(["0.2", "0.16", "0.24"]),
                  support_on_build_plate_only=str(rng.randrange(2)),
                  independent_support_layer_height=str(rng.randrange(2)),
                  support_top_z_distance=rng.choice(["0", "0.2", "0.15"]),
                  raft_layers=str(rng.choice([0, 0, 1, 3])),
                  filament_diameter="1.75,1.75" if multi else "1.75")
    print(json.dumps(dict(config=config, h=rng.randint(10, 48)/10,
                          w=rng.randint(90, 180)/10, multi=multi, ledge=rng.choice([True, False]))))
