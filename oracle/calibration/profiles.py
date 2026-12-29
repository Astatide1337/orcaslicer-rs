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
