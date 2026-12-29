"""bundles.py SEED COUNT: imports made-up preset files with the original (oracle/presets/main.cpp) and the port.

Compares every file that both write to the folder of the user, the questions about presets that exist, and the number
of presets. Each case imports twice, so that the second import finds presets."""
import os, sys; sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")); import limit
import json, random, subprocess, tempfile, zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
CPP = Path(os.environ.get("ORCA_PRESETS_ORACLE", Path.home() / ".cache/orcaslicer-rs/presets/main"))
RUST = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")) / "release/examples/presets_replay"
KEYS = {"printer": "printer_settings_id", "process": "print_settings_id", "filament": "filament_settings_id"}


def preset(rng, kind, name):
    data = {"name": name, "version": rng.choice(["2.5.5"] * 6 + ["2.5.5.1", "01.09.00.00", "x"]), "from": "User"}
    data[KEYS[kind]] = [name] if kind == "filament" else name
    if kind == "printer":
        data["nozzle_diameter"] = [str(rng.choice([0.2, 0.4, 0.6]))]
        data["printer_notes"] = "note %d" % rng.randrange(9)
        if rng.random() < 0.3:
            data["bed_custom_texture"] = "/elsewhere/texture.png"
    elif kind == "process":
        data["wall_loops"] = str(rng.randrange(1, 9))
    else:
        data["filament_cost"] = [str(rng.randrange(99))]
        if rng.random() < 0.3:
            data["nozzle_temperature"] = [str(200 + rng.randrange(40)) for _ in range(rng.randrange(1, 4))]
        if rng.random() < 0.15:
            data["filament_extruder_variant"] = ["Direct Drive Standard", "Bowden Standard"][:rng.randrange(1, 3)]
    if rng.random() < 0.15:
        # The original loses the settings of a preset that names itself (docs/DECISIONS.md).
        data["inherits"] = rng.choice([p for p in ("Unknown parent", "Mine 0", "Mine 1", "") if p != name])
    if rng.random() < 0.05:
        del data[rng.choice(["version", KEYS[kind], "name"])]
    return data


def manifest(rng, files):
    data = {"bundle_id": "offline_%d" % rng.randrange(99), "bundle_type": "printer config bundle",
            "imported_time": 1712345678, "id": rng.choice(["one"] * 5 + ["two", "../up"])}
    for key, value in [("name", "Shared"), ("version", "1.2.0"), ("author", "Somebody"), ("description", "Text"),
                       ("updated_time", 5), ("print_presets", ["_local/x/Fine"])]:
        if rng.random() < 0.4:
            data[key] = value
    if rng.random() < 0.08:
        data[rng.choice(["version", "author", "imported_time", "printer_presets"])] = rng.choice([[1], "soon"])
    assets = {}
    for printer in [f for f in files if f.startswith("printer/")] + ["printer/missing.json"]:
        if rng.random() < 0.6:
            number = rng.randrange(3)
            assets[printer] = {}
            for option, names in [("bed_custom_texture", ["texture.png", "texture.SVG", "texture.txt", "other.png"]),
                                  ("bed_custom_model", ["model.stl", "model.obj", "../model.stl"])]:
                if rng.random() < 0.8:
                    folder = rng.choice(["bed/%d/" % number] * 6 + ["bed/x/", "bed/", "bed\\%d\\" % number])
                    assets[printer][option] = folder + rng.choice([names[0]] * 4 + names)
    if assets:
        data["printer_asset"] = assets
    return data, [name for given in assets.values() for name in given.values()]


def archive(rng, path):
    files = {}
    for kind in KEYS:
        for _ in range(rng.randrange(3)):
            name = "Mine %d" % rng.randrange(2)
            files[rng.choice([kind + "/", kind + "/", ""]) + name + ".json"] = json.dumps(preset(rng, kind, name))
    if rng.random() < 0.3:
        files["notes.txt"] = "not a preset"
    if rng.random() < 0.2:
        files["deep/bundle_structure.json"] = "{}"
    with zipfile.ZipFile(path, "w") as out:
        assets = []
        if path.suffix != ".zip" or rng.random() < 0.2:
            data, assets = manifest(rng, files)
            out.writestr("bundle_structure.json", rng.choice([json.dumps(data)] * 12 + ["{"]))
        for name, text in files.items():
            out.writestr(name, text)
        for name in dict.fromkeys(name.replace("\\", "/") for name in assets):
            if rng.random() < 0.9:
                out.writestr(name, rng.randbytes(20))


def run(program, home, path, answers):
    env = {**os.environ, "HOME": str(home), "XDG_CONFIG_HOME": str(home), "IMPORT_ANSWERS": answers}
    for name in ("DISPLAY", "WAYLAND_DISPLAY"):
        env.pop(name, None)
    done = subprocess.run([program, home, home / "result", path], env=env, capture_output=True)
    if done.returncode:
        raise SystemExit((program, path, done.returncode, done.stderr[-600:]))
    user = home / "user/default"
    files = {str(p.relative_to(user)): p.read_bytes().replace(str(home).encode(), b"HOME") for p in user.rglob("*") if p.is_file()}
    return (home / "result").read_bytes(), files


def main():
    seed, count = map(int, sys.argv[1:3])
    rng, written, asked, beds = random.Random(seed), 0, 0, 0
    keep = os.environ.get("KEEP")
    with tempfile.TemporaryDirectory() as folder:
        for case in range(count):
            root = Path(keep or folder) / str(case)
            homes = {name: root / name for name in ("cpp", "rust")}
            for home in homes.values():
                home.mkdir(parents=True)
            for turn in range(2):
                kind = rng.choice(["orca_printer", "orca_bundle", "orca_filament", "zip", "json"])
                path = root / f"{turn}interchange.{kind}"
                if kind == "json":
                    group = rng.choice(list(KEYS))
                    path.write_text(json.dumps(preset(rng, group, "Mine %d" % rng.randrange(2))))
                else:
                    archive(rng, path)
                answers = "".join(rng.choice("0123") for _ in range(4))
                a, b = (run(program, homes[name], path, answers) for name, program in (("cpp", CPP), ("rust", RUST)))
                if a != b:
                    differ = sorted(k for k in a[1].keys() | b[1].keys() if a[1].get(k) != b[1].get(k))
                    raise SystemExit(f"case {case} turn {turn} {kind} answers {answers}: {a[0]} {b[0]} files {differ}")
            written += len(a[1])
            asked += a[0].count(b"\n") - 1
            beds += sum("/bed/" in name for name in a[1])
    print(f"seed {seed}: {count} cases identical, {written} files, {asked} questions in second imports, {beds} bed files")


main()
