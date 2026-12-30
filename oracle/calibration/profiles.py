"""Generate merged single-nozzle requests using the upstream presets oracle."""
import json
import os
import random
import re
import subprocess


def merged(profiles, work, exe, seed):
    vendor = ("Creality", "Prusa", "Elegoo")[(seed - 9200) % 3]
    rng = random.Random(seed)
    index = json.loads((profiles / (vendor + ".json")).read_text(encoding="utf-8-sig"))

    def options(kind):
        items = {}
        for entry in index[kind + "_list"]:
            path = profiles / vendor / entry["sub_path"]
            obj = json.loads(path.read_text(encoding="utf-8-sig"))
            items[obj["name"]] = obj
        return items

    def resolve(items, name, key):
        while name in items:
            obj = items[name]
            if key in obj:
                return obj[key]
            name = obj.get("inherits")

    machines, filaments, processes = map(options, ["machine", "filament", "process"])
    names = [name for name, m in machines.items() if m.get("instantiation") == "true"
             and resolve(machines, name, "nozzle_diameter") == ["0.4"]]
    rng.shuffle(names)
    for machine in names:
        def fit(items):
            return [name for name, obj in items.items() if obj.get("instantiation") == "true"
                    and machine in (resolve(items, name, "compatible_printers") or [])]

        fs, ps = fit(filaments), fit(processes)
        if fs and ps:
            break
    else:
        raise ValueError(f"No compatible profiles for {vendor}")
    request = [machine, rng.choice(fs), rng.choice(ps), 2]
    print(request, flush=True)
    home = work / "home"
    home.mkdir(exist_ok=True)
    out = work / "config"
    subprocess.run([exe, home, out, profiles, "OrcaFilamentLibrary", vendor],
                   input=json.dumps(request) + "\n", text=True, check=True,
                   env=dict(os.environ, HOME=str(home), TMPDIR=str(work)), timeout=120)
    # The penultimate record is full_config(), before the secure subset.
    cfg = json.loads(out.read_text().splitlines()[-2])
    selected = [cfg[key].strip('"') for key in ("printer_settings_id", "filament_settings_id", "print_settings_id")]
    if selected != request[:3]:
        raise ValueError(f"Preset fallback to {selected}")
    # Presets replay appends the binary representation to serialized options.
    bits = re.compile(r"(#[a-f0-9]{16})+$")
    return "".join(f"{k}={bits.sub('', v)}\n" for k, v in cfg.items())


def nozzle_profiles(profiles):
    """Use the shipped logical extruder and variant tables with randomized process settings."""
    for vendor, name in (
        ("BBL", "Bambu Lab H2D 0.4 nozzle"),
        ("BBL", "Bambu Lab H2C 0.4 nozzle"),
        ("BBL", "Bambu Lab X2D 0.4 nozzle"),
        ("Prusa", "Prusa XL 5T 0.4 nozzle"),
        ("Snapmaker", "Snapmaker J1 (0.4 nozzle)"),
    ):
        machine = profiles / vendor / "machine"
        preset = {}
        parent = name
        while parent:
            profile = json.loads((machine / (parent + ".json")).read_text(encoding="utf-8-sig"))
            preset = profile | preset
            parent = profile.get("inherits")
        diameters = preset["nozzle_diameter"]
        count = len(diameters)
        drive = preset.get("extruder_type", ["Direct Drive"] * count)
        volume = preset.get("default_nozzle_volume_type", ["Standard"] * count)
        selected = [d + " " + v for d, v in zip(drive, volume)]
        variant_lists = preset.get("extruder_variant_list", selected)
        variants = [v.strip() for row in variant_lists for v in row.split(",")]
        ids = [i for i, row in enumerate(variant_lists, 1) for _ in row.split(",")]
        filament_variants = list(dict.fromkeys(variants))
        options = {
            "printer_model": preset["printer_model"],
            "nozzle_diameter": ",".join(diameters),
            "extruder_type": ",".join(drive),
            "nozzle_volume_type": ",".join(volume),
            "extruder_variant_list": ";".join(variant_lists),
            "print_extruder_variant": ";".join(variants),
            "print_extruder_id": ",".join(map(str, ids)),
            "filament_extruder_variant": ";".join(filament_variants),
            "filament_self_index": ",".join("1" for _ in filament_variants),
            "max_layer_height": ",".join("0.34" for _ in diameters),
            "outer_wall_speed": ",".join("60" for _ in variants),
            "inner_wall_speed": ",".join("100" for _ in variants),
            "internal_solid_infill_speed": ",".join("100" for _ in variants),
            "top_surface_speed": ",".join("100" for _ in variants),
        }
        maximum = preset.get("extruder_max_nozzle_count", [])
        if any(int(n) > 1 for n in maximum):
            options.update({
                "extruder_max_nozzle_count": ",".join(maximum),
                "extruder_nozzle_stats": "Standard#1;Standard#2|High Flow#1",
                "physical_extruder_map": ",".join(preset["physical_extruder_map"]),
                "extruder_ams_count": "1#0|4#1;1#0|4#1",
            })
        yield preset["printer_model"].replace(" ", "_"), options, count
