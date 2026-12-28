"""Single and overlapping multi-object plates with real first-layer volume groups."""
import json
import random
import sys

rng = random.Random(int(sys.argv[1]))
modes = "outer_only inner_only outer_and_inner brim_ears painted auto_brim no_brim".split()
for i in range(int(sys.argv[2])):
    objects = []
    for j in range(1 if i % 2 == 0 else rng.randint(2, 4)):
        mode = modes[(i + j) % len(modes)]
        w, d, h = rng.randint(7, 22), rng.randint(7, 22), 1
        if mode == "auto_brim":
            w, d, h = rng.choice([1, 2, 7]), rng.randint(2, 8), rng.randint(12, 23)
        x, y = 18 + 23 * j, 30 + rng.randint(-5, 5)
        instances = [[x, y]]
        if rng.random() < 0.3:
            instances.append([x, y + d + 3])
        config = dict(
            brim_type=mode,
            brim_width=str(rng.uniform(1, 7)),
            brim_object_gap=str(rng.choice([0, 0.1, 0.25])),
            brim_ears_outer_only=str(rng.randrange(2)),
            brim_ears_max_angle=str(rng.choice([90, 120, 150])),
            brim_ears_detection_length=str(rng.choice([0, 1, 2])),
            support_filament="1",
            brim_use_efc_outline=str(rng.randrange(2)),
            elefant_foot_compensation="0.15",
            elefant_foot_compensation_layers="1",
        )
        objects.append(dict(
            w=w, d=d, h=h, config=config, instances=instances,
            tree=rng.random() < 0.3,
            normal=rng.random() < 0.4,
            second=rng.random() < 0.3,
            hole=w > 3 and (i % 7 in (1, 2) or rng.random() < 0.5),
            ears=[[0, 0, 0, 3.25], [w, d, 0, 4], [w / 4, d / 4, 0, 2], [0, d, 1, 4]],
        ))
    print(json.dumps(dict(objects=objects, origin=rng.choice([0, 0, 4]), combine=bool(rng.randrange(2)))))
