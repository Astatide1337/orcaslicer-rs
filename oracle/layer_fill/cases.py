import json
import random
import sys

rng = random.Random(int(sys.argv[1]))
identity = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0]
patterns = "grid rectilinear triangles cubic honeycomb gyroid line concentric 3dhoneycomb adaptivecubic alignedrectilinear archimedeanchords crosshatch crosszag hilbertcurve lateral-honeycomb lateral-lattice lightning lockedzag monotonic monotonicline octagramspiral quartercubic spiralinset supportcubic tpmsd tpmsfk tri-hexagon zigzag".split()
for i in range(int(sys.argv[2])):
    w, h = rng.randrange(9, 25), rng.randrange(8, 20)
    vertices = [[x, y, z] for z in (0, 6) for x, y in ((0, 0), (w, 0), (w, h), (0, h))]
    faces = [[0, 2, 1], [0, 3, 2], [4, 5, 6], [4, 6, 7]]
    for a in range(4):
        b = (a + 1) % 4
        faces.extend([[a, b, b + 4], [a, b + 4, a + 4]])
    volume = dict(vertices=vertices, faces=faces, matrix=identity.copy(), config={}, type=0, colors={}, fuzzy={})
    obj = dict(volumes=[volume], config={}, instances=[identity], ranges=[], tool_changes=[])
    rotation = ["", "15,45,90", "+30/3", "10! +60N4", "+45Z1mm"][i % 5]
    config = dict(sparse_infill_pattern=patterns[i % len(patterns)], sparse_infill_density=f"{rng.randrange(15,55)}%",
                  top_shell_layers="2", bottom_shell_layers="2", layer_height="0.2",
                  sparse_infill_rotate_template=rotation, ironing_type="top", ironing_spacing="0.23", ironing_flow="13%", ironing_angle="21", ironing_pattern=["rectilinear","concentric"][i%2])
    if i >= len(patterns):
        solid = "monotonic monotonicline rectilinear alignedrectilinear concentric spiralinset hilbertcurve archimedeanchords octagramspiral".split()
        config.update(fill_multiline=str(1 + i % 3), infill_anchor="170%", infill_anchor_max="3.2",
                      top_surface_pattern=solid[i % 9], bottom_surface_pattern=solid[(i+2) % 9],
                      internal_solid_infill_pattern=solid[(i+4) % 9], solid_infill_direction="34",
                      ironing_type=["topmost", "solid", "top"][i % 3], separated_infills="1")
        if i % 4 == 0:
            other = dict(volume, matrix=identity.copy(), config={"sparse_infill_density": "31%"})
            other["matrix"][3] = w + 4
            obj["volumes"].append(other)
    if i >= 58 and i % 7 == 0:
        # A single connected mesh with a horizontal unsupported span.
        profile = [(0, 0), (4, 0), (4, 4.4), (w+1, 4.4), (w+1, 0), (w+5, 0), (w+5, 6), (0, 6)]
        vertices = [[x, y, z] for y in (0, h) for x, z in profile]
        faces = [[0,1,2], [0,2,7], [2,3,7], [3,6,7], [3,4,5], [3,5,6]]
        faces += [[a+8, c+8, b+8] for a,b,c in faces]
        for a in range(8):
            b = (a+1) % 8
            faces.extend([[a,a+8,b+8],[a,b+8,b]])
        obj["volumes"] = [dict(volume, vertices=vertices, faces=faces)]
    elif i >= 58 and i % 11 == 0:
        volume["matrix"][0] = 2.75/w
    if i >= 58 and i % 5 == 0:
        config.update(adaptive_infill_mode="distance_warp", adaptive_infill_interior_density="12%")
    if i >= 145:
        config.update(center_of_surface_pattern=["each_model", "each_assembly"][i % 2],
                      top_surface_fill_order="outward", bottom_surface_fill_order="inward",
                      sparse_infill_smooth_factor="14%", top_layer_direction="72", bottom_layer_direction="39",
                      bridge_density="86%", internal_bridge_density="91%", infill_shift_step="0.16",
                      symmetric_infill_y_axis="1", ironing_inset="0.34")
        rotation = ["+60*2N4", "+45n-3", "+90L5", "+60l4", "+60Q4", "+30q4", "+60U3", "+30u3",
                    "+27$5", "+80|3", "+85#4", "20! +30/3", "+45Z2mm", "+40z2#", "+50/20%",
                    "+30~5", "+20^4"][i % 17]
        if "~" in rotation or "^" in rotation:
            config["sparse_infill_rotate_template"] = rotation
    print(json.dumps(dict(config=config, objects=[obj], rotation=rotation, large=i%2==1)))
