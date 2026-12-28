"""Requests for the print oracle: cases.py <seed> <count> [steps]

With steps, the programs go on with the walls and the surfaces for the infill."""
import json
import math
import random
import sys

r = random.Random(int(sys.argv[1]))
pick = lambda *options: r.choice(options)
chance = lambda p: r.random() < p

OBJECT = {
    "layer_height": ["0.2", "0.3", "0.12", "0.4"],
    "raft_layers": ["0", "0", "1", "3"],
    "enable_support": ["0", "1"],
    "enforce_support_layers": ["0", "2"],
    "support_filament": ["0", "1", "2", "4"],
    "support_interface_filament": ["0", "1", "3"],
    "support_top_z_distance": ["0", "0.2", "0.15"],
    "brim_type": ["auto_brim", "no_brim", "outer_only"],
    "brim_width": ["0", "5"],
    "slice_closing_radius": ["0.049", "0", "0.2"],
    "slicing_mode": ["regular", "even_odd", "close_holes"],
    "elefant_foot_compensation": ["0", "0.15", "0.4"],
    "elefant_foot_compensation_layers": ["1", "3"],
    "xy_contour_compensation": ["0", "0.1", "-0.1", "0.3", "-0.03"],
    "xy_hole_compensation": ["0", "0.1", "-0.1", "0.05"],
    "precise_z_height": ["0", "1"],
    "line_width": ["0", "0.45", "110%"],
    "make_overhang_printable_angle": ["90", "55", "30"],
    "make_overhang_printable_hole_size": ["0", "4", "100"],
    "mmu_segmented_region_max_width": ["0", "1.2"],
    "mmu_segmented_region_interlocking_depth": ["0", "0.4"],
    "wall_generator": ["classic", "arachne"],
    "interlocking_beam": ["0", "1", "1"],
    "interlocking_beam_width": ["0.8", "1.5", "0"],
    "interlocking_orientation": ["22.5", "0", "24"],
    "interlocking_beam_layer_count": ["2", "1", "3"],
    "interlocking_depth": ["2", "3"],
    "interlocking_boundary_avoidance": ["2", "0", "1"],
    "support_type": ["normal(auto)", "tree(auto)", "tree(manual)"],
}
REGION = {
    "wall_loops": ["0", "2", "3"],
    "top_shell_layers": ["0", "4"],
    "bottom_shell_layers": ["0", "3"],
    "bottom_shell_thickness": ["0", "1.05"],
    "sparse_infill_density": ["0%", "15%", "100%"],
    "sparse_infill_pattern": ["grid", "gyroid", "crosshatch"],
    "outer_wall_filament_id": ["0", "1", "2", "5"],
    "inner_wall_filament_id": ["0", "2"],
    "sparse_infill_filament_id": ["0", "3"],
    "internal_solid_filament_id": ["0", "1"],
    "fuzzy_skin": ["none", "external", "all", "disabled_fuzzy"],
    "outer_wall_line_width": ["0", "0.42", "100%"],
    "inner_wall_speed": ["60", "100", "30,40"],
    "make_overhang_printable": ["0", "1", "1"],
    "hole_to_polyhole": ["0", "1", "1"],
    "hole_to_polyhole_threshold": ["0.01", "0.1", "5%"],
    "hole_to_polyhole_twisted": ["0", "1"],
    "hole_to_polyhole_max_edges": ["128", "6"],
    "top_color_penetration_layers": ["0", "2", "5"],
    "bottom_color_penetration_layers": ["0", "3"],
    "gap_infill_speed": ["0", "30"],
    "zaa_enabled": ["0", "0", "0", "1"],
    "zaa_min_z": ["0.05", "0.06"],
    "seam_slope_type": ["none", "external"],
}
PRINT = {
    "spiral_mode": ["0", "0", "0", "1"],
    "resolution": ["0.01", "0", "0.1"],
    "enable_prime_tower": ["0", "1"],
    "wipe_tower_filament": ["0", "2"],
    "timelapse_type": ["0", "1"],
    "initial_layer_print_height": ["0.2", "0.3", "0.15"],
    "print_sequence": ["by layer", "by object"],
    "retraction_length": ["0.8", "1.2,0.4", "0"],
    "wipe": ["1", "0"],
    "z_hop": ["0.4", "0"],
    "wipe_tower_x": ["15", "20"],
    "reduce_infill_retraction": ["0", "1"],
    "machine_start_gcode": ["G28 ; home", ""],
    "filament_map_mode": ["Auto For Flush", "Manual"],
}
STEPS = len(sys.argv) > 3
if STEPS:
    OBJECT |= {
        "interface_shells": ["0", "1"],
        "enable_extra_bridge_layer": ["disabled", "external_bridge_only", "internal_bridge_only", "apply_to_all"],
        "dont_filter_internal_bridges": ["disabled", "limited", "nofilter"],
        "internal_bridge_density": ["100%", "70%"],
        "thick_internal_bridges": ["0", "1"],
        "elefant_foot_layers_density": ["100%", "60%"],
        "thick_bridges": ["0", "1"],
        "bridge_no_support": ["0", "1"],
        "support_interface_top_layers": ["0", "2"],
        "max_bridge_length": ["0", "10"],
        "wall_generator": ["classic", "arachne"],
    }
    PRINT |= {"enable_arc_fitting": ["disabled", "enabled", "sparse_infill"]}
    REGION |= {
        "wall_loops": ["0", "1", "2", "3", "5"],
        "ensure_vertical_shell_thickness": ["none", "ensure_critical_only", "ensure_moderate", "ensure_all"],
        "top_shell_layers": ["0", "1", "4"],
        "top_shell_thickness": ["0", "0.8", "1.5"],
        "bottom_shell_layers": ["0", "1", "3"],
        "sparse_infill_density": ["0%", "15%", "40%", "100%"],
        "counterbore_hole_bridging": ["none", "partiallybridge", "sacrificiallayer"],
        "top_surface_expansion": ["0", "0.5", "2"],
        "top_surface_expansion_margin": ["0", "0.3"],
        "top_surface_expansion_direction": ["inward_and_outward", "inward", "outward"],
        "top_surface_density": ["100%", "50%", "0%"],
        "extra_solid_infills": ["", "5", "3#2", "2,4#2,9"],
        "infill_combination": ["0", "1"],
        "infill_combination_max_layer_height": ["100%", "0.25", "0"],
        "sparse_infill_pattern": """monotonic monotonicline rectilinear alignedrectilinear zigzag crosszag lockedzag line
            grid triangles tri-hexagon cubic adaptivecubic quartercubic supportcubic lightning honeycomb 3dhoneycomb
            lateral-honeycomb lateral-lattice crosshatch tpmsd tpmsfk gyroid concentric spiralinset hilbertcurve
            archimedeanchords octagramspiral hilbertcurve octagramspiral lightning""".split(),
        "infill_direction": ["45", "0", "100"],
        "sparse_infill_rotate_template": ["", "", "0,30,90", "+15"],
        "internal_bridge_angle": ["0", "0", "20", "100"],
        "bridge_density": ["100%", "80%"],
        "bottom_surface_density": ["100%", "60%"],
        "separated_infills": ["0", "1"],
        "adaptive_infill_mode": ["disabled", "disabled", "distance_warp", "smooth_blend", "stepped_shells", "lobes", "normal_z", "normal_y"],
        "gyroid_optimized": ["0", "1"],
        "fill_multiline": ["1", "1", "2"],
        "lightning_overhang_angle": ["40", "20"],
        "ironing_type": ["no ironing", "top", "topmost", "solid"],
        "ironing_pattern": ["rectilinear", "concentric"],
        "internal_solid_infill_pattern": ["monotonic", "rectilinear", "concentric", "monotonicline", "alignedrectilinear"],
        "top_surface_pattern": ["monotonicline", "monotonic", "concentric", "hilbertcurve", "octagramspiral", "archimedeanchords"],
        "bottom_surface_pattern": ["monotonic", "rectilinear", "concentric"],
        "detect_narrow_internal_solid_infill": ["1", "0"],
        "infill_wall_overlap": ["15%", "40%"],
        "infill_anchor": ["400%", "0", "2"],
        "infill_anchor_max": ["20", "0", "5"],
        "minimum_sparse_infill_area": ["15", "0", "40"],
        "bridge_angle": ["0", "0", "30", "120"],
        "relative_bridge_angle": ["0", "1"],
        "align_infill_direction_to_model": ["0", "1"],
        "bridge_flow": ["1", "0.8", "1.3"],
        "bridge_line_width": ["100%", "0", "0.5"],
        "detect_overhang_wall": ["0", "1"],
        "detect_thin_wall": ["0", "1"],
        "only_one_wall_top": ["0", "1"],
        "extra_perimeters_on_overhangs": ["0", "1"],
        "internal_solid_infill_line_width": ["0", "0.6", "0.35"],
    }


def some(options, n):
    return {k: r.choice(options[k]) for k in r.sample(sorted(options), r.randrange(min(n, len(options)) + 1))}


def ring(n, radius, z, x=0, y=0, turn=0):
    return [[x + radius * math.cos(turn + i * math.tau / n), y + radius * math.sin(turn + i * math.tau / n), z] for i in range(n)]


def tube(n, outer, inner, height, inner_n):
    """A cylinder with a round hole all the way through."""
    v = ring(n, outer, 0) + ring(n, outer, height) + ring(n, inner, 0) + ring(n, inner, height)
    f = []
    for i in range(n):
        j = (i + 1) % n
        f += [[i, j, n + j], [i, n + j, n + i]]
        f += [[2 * n + j, 2 * n + i, 3 * n + i], [2 * n + j, 3 * n + i, 3 * n + j]]
        f += [[j, i, 2 * n + i], [j, 2 * n + i, 2 * n + j]]
        f += [[n + i, n + j, 3 * n + j], [n + i, 3 * n + j, 3 * n + i]]
    return v, f


def solid(n, radii, zs):
    v = [p for q, z in zip(radii, zs) for p in ring(n, q, z)]
    k = len(zs)
    f = [[a * n + i, a * n + (i + 1) % n, a * n + n + (i + 1) % n] for a in range(k - 1) for i in range(n)]
    f += [[a * n + i, a * n + n + (i + 1) % n, a * n + n + i] for a in range(k - 1) for i in range(n)]
    f += [[0, i + 1, i] for i in range(1, n - 1)] + [[(k - 1) * n, (k - 1) * n + i, (k - 1) * n + i + 1] for i in range(1, n - 1)]
    return v, f


def mesh(height):
    shape = r.random()
    if shape < 0.35:
        return solid(4, [r.uniform(2, 12)] * 2, [0, height])
    if shape < 0.65:
        outer = r.uniform(3, 12)
        return tube(pick(8, 12, 24, 40), outer, outer * r.uniform(0.2, 0.85), height, 0)
    k = r.randrange(2, 5)
    return solid(r.randrange(3, 12), [r.uniform(0.5, 12) for _ in range(k)], sorted([0, height, *(r.uniform(0, height) for _ in range(k - 2))]))


def place(x, y, z, turned):
    a = pick(0, math.pi / 4, r.uniform(0, 7)) if turned else 0
    s = pick(1, 1, 1.5, r.uniform(0.5, 2)) if turned else 1
    mirror = -1 if turned and chance(0.2) else 1
    return [s * math.cos(a) * mirror, -s * math.sin(a), 0, x, s * math.sin(a) * mirror, s * math.cos(a), 0, y, 0, 0, s, z]


def paint(faces, colors):
    """Whole triangles, or triangles split into two to four."""
    leaf = lambda: pick("0", *["4", "8", "0C", "1C"][:colors])

    def tree(depth):
        if depth and chance(0.3):
            n = r.randrange(1, 4)
            return "".join(tree(depth - 1) for _ in range(n + 1)) + "%X" % (n | r.randrange(3) << 2)
        return leaf()
    return {str(i): tree(2) for i in r.sample(range(faces), min(faces, pick(1, 4, 12, faces // 2)))}


def model_object(filaments, painted):
    height = pick(1, 2, 3, r.uniform(0.5, 4))
    volumes = []
    for i in range(pick(1, 1, 1, 2, 2, 3, 4, 6)):
        kind = 0 if i == 0 else pick(0, 0, 1, 2, 2, 3, 4)
        v, f = mesh(height if i == 0 else pick(height, 1, r.uniform(0.3, 3)))
        x, y = (0, 0) if i == 0 or chance(0.3) else (r.uniform(-12, 12), r.uniform(-12, 12))
        config = some(REGION, pick(0, 2, 5)) if kind in (0, 2) else {}
        if chance(0.4) and kind in (0, 2):
            config["extruder"] = str(r.randrange(0, filaments + 1))
        volumes.append({
            "vertices": v, "faces": f, "type": kind, "config": config,
            "matrix": place(x, y, 0 if i == 0 else pick(0, r.uniform(-0.5, 2)), chance(0.3)),
            "colors": paint(len(f), max(filaments, 2)) if painted and kind == 0 and chance(0.6) else {},
            "fuzzy": paint(len(f), 1) if painted and kind == 0 and chance(0.3) else {},
        })
    ranges = []
    if chance(0.3):
        for _ in range(r.randrange(1, 4)):
            lo = round(r.uniform(0, height), 1)
            ranges.append([lo, lo + pick(0.5, 1, 7), {"layer_height": pick("0.1", "0.2", "0.35"), **some(REGION, 3), **({"extruder": pick("0", "1", "2")} if chance(0.4) else {})}])
    turn = chance(0.4)
    return {
        "config": {**some(OBJECT, pick(0, 3, 8)), **some(REGION, pick(0, 3)), **({"extruder": pick("1", "2")} if chance(0.5) else {})},
        "volumes": volumes, "ranges": ranges,
        "instances": [place(r.uniform(-90, 90), r.uniform(-90, 90), 0, turn) for _ in range(pick(1, 1, 1, 2, 3))],
        "tool_changes": [[r.uniform(0, height), r.randrange(1, 5)] for _ in range(r.randrange(3))] if chance(0.2) else [],
    }


def settings(filaments):
    c = {**some(OBJECT, pick(0, 4, 12)), **some(REGION, pick(0, 4, 12)), **some(PRINT, pick(0, 2, 8))}
    row = lambda values: ",".join(r.choice(values) for _ in range(filaments))
    c["filament_diameter"] = ",".join(["1.75"] * filaments)
    c["filament_colour"] = ";".join(["#FF0000"] * filaments)
    if chance(0.4):
        c["filament_shrink"] = row(["100%", "100%", "99%"])
        c["filament_shrinkage_compensation_z"] = row(["100%", "99.5%"])
    if chance(0.3):
        c["filament_retraction_length"] = row(["nil", "1.1", "0.5"])
        c["filament_z_hop"] = row(["nil", "0.2"])
    if chance(0.2):
        c["filament_type"] = ";".join(pick("PLA", "PETG") for _ in range(filaments))
    if chance(0.3):
        variants(c, filaments)
    return c


def variants(c, filaments):
    """Printers with several nozzles, and settings with a column for each variant of an extruder."""
    nozzles = pick(1, 2, 2, 3)
    drives, flows = ["Direct Drive", "Bowden"], ["Standard", "High Flow"]
    c["nozzle_diameter"] = ",".join(pick("0.4", "0.4", "0.6", "0.2") for _ in range(nozzles))
    c["extruder_type"] = ",".join(pick("Direct Drive", *drives) for _ in range(nozzles))
    c["nozzle_volume_type"] = ",".join(pick("Standard", *flows) for _ in range(nozzles))

    def table(count, name, id_name, values):
        rows = [(i, d, f) for i in range(1, count + 1) for d in drives for f in flows if (d, f) == ("Direct Drive", "Standard") or chance(0.4)]
        c[id_name] = ",".join(str(i) for i, _, _ in rows)
        c[name] = ";".join(f"{d} {f}" for _, d, f in rows)
        for key, options in values.items():
            if chance(0.5):
                c[key] = ",".join(pick(*options) for _ in rows)
    table(nozzles, "printer_extruder_variant", "printer_extruder_id", {"retraction_length": ["0.8", "0.4", "2"], "z_hop": ["0.4", "0.1"]})
    table(nozzles, "print_extruder_variant", "print_extruder_id", {"inner_wall_speed": ["60", "90", "120"], "gap_infill_speed": ["0", "30"]})
    table(filaments, "filament_extruder_variant", "filament_self_index", {"nozzle_temperature": ["200", "210", "230"], "filament_retraction_length": ["nil", "1.1", "0.5"]})
    c["filament_map"] = ",".join(str(r.randrange(1, nozzles + 1)) for _ in range(filaments))
    if chance(0.3):
        c["filament_volume_map"] = ",".join(pick("0", "1") for _ in range(filaments))


def ironing(case, filaments):
    """Settings lists shorter than the number of filaments, and enough regions with equal settings to lose their order."""
    c = case["config"]
    c.update(ironing_type=pick("top", "solid"), top_surface_filament_id=str(r.randrange(1, filaments + 1)))
    for key, values in {"spacing": ["nil", "0.1", "0.3"], "flow": ["nil", "10", "20"], "inset": ["nil", "0", "0.2"], "speed": ["nil", "15"]}.items():
        if chance(0.6):
            c["filament_ironing_" + key] = ",".join(pick(*values) for _ in range(r.randrange(1, filaments + 1)))
    if chance(0.5):
        volumes = []
        for i in range(r.randrange(15, 40)):
            v, f = solid(4, [3, 3], [0, 1])
            density = {"sparse_infill_density": f"{10 + i}%"}
            if chance(0.2):
                density["ironing_angle"] = "45"
            volumes.append({"vertices": v, "faces": f, "type": 0, "config": density, "matrix": place(i % 7 * 7, i // 7 * 7, 0, False), "colors": {}, "fuzzy": {}})
        case["objects"] = [{"config": {}, "volumes": volumes, "ranges": [], "instances": [place(0, 0, 0, False)], "tool_changes": []}]


for _ in range(int(sys.argv[2])):
    filaments = pick(1, 1, 2, 3, 4)
    painted = chance(0.25) and not STEPS
    first = {"config": settings(filaments), "objects": [model_object(filaments, painted) for _ in range(pick(1, 1, 1, 2))]}
    if chance(0.01):
        first["objects"] = []
    if STEPS and chance(0.5):
        # Solid infill over sparse infill of every kind.
        keys = ["sparse_infill_pattern", "dont_filter_internal_bridges", "enable_extra_bridge_layer", "internal_bridge_angle",
                "adaptive_infill_mode", "infill_direction", "sparse_infill_rotate_template", "thick_internal_bridges"]
        first["config"].update({k: r.choice({**OBJECT, **REGION}[k]) for k in keys})
        first["config"].update(sparse_infill_density=pick("10%", "25%", "60%"), top_shell_layers=pick("1", "3"), spiral_mode="0")
    passes = [first]
    if chance(0.25):
        again = json.loads(json.dumps(first))
        if chance(0.7):
            again["config"].update(some({**OBJECT, **REGION, **PRINT}, 5))
        if chance(0.3):
            again["objects"] = [model_object(filaments, painted)]
        passes.append(again)
    if STEPS and chance(0.2):
        ironing(first, filaments)
    print(json.dumps({"bbl": chance(0.3), "passes": passes, **({"steps": 1} if STEPS else {})}, separators=(",", ":")))
