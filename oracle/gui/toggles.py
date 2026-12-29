"""Compare every line, field and automatic adjustment against the compiled FFF body."""

from pathlib import Path
import random
import re
import subprocess
import tempfile
import os

src = Path.home() / ".local/share/orcaslicer-rs/reference/src"
cpp = (src / "slic3r/GUI/ConfigManipulation.cpp").read_text()
body = re.search(r"void ConfigManipulation::toggle_print_fff_options\(.*?\n\}", cpp, re.S)[0]
tab = (src / "slic3r/GUI/Tab.cpp").read_text()
for name in ("TabPrinter", "TabFilament"):
    body += "\n" + re.search(r"void " + name + r"::toggle_options\(\).*?\n\}", tab, re.S)[0]
body += "\n" + re.search(r"void ConfigManipulation::update_print_fff_config\(.*?\n\}", cpp, re.S)[0]
body += "\n" + re.search(r"int ConfigManipulation::show_spiral_mode_settings_dialog\(.*?\n\}", cpp, re.S)[0]
lib = src / "libslic3r"
hpp = "\n".join(
    (lib / f).read_text()
    for f in ["PrintConfig.hpp", "PrintConfigConstants.hpp", "Config.hpp", "CommonDefs.hpp", "BeltBrim.hpp"]
)
hpp = re.sub(r"//[^\n]*|/\*.*?\*/", "", hpp, flags=re.S)
types = []
limits = {}
for name in sorted(set(re.findall(r"<(\w+)>", body)) | {"ZHopType"}):
    if name.startswith("ConfigOption") or name in {
        "int",
        "double",
        "size_t",
        "string",
        "bool",
        "void",
        "Field",
        "DynamicConfig",
    }:
        continue
    enum = re.search(r"enum\s+(?:class\s+)?" + name + r"\s*(?::\s*[\w ]+)?\s*\{([^}]*)\}\s*;", hpp)
    assert enum, name
    types.append(enum[0])
    limits[name] = len(enum[1].strip().rstrip(",").split(","))
for name in [
    "is_separable_infill_pattern",
    "is_smoothable_infill_pattern",
    "is_adaptive_infill_pattern",
    "is_tree",
    "is_auto",
]:
    types.append(re.search(r"inline bool " + name + r"\([^{}]*\{(?:[^{}]|\{[^{}]*\})*\}", hpp)[0])
types.extend(re.findall(r"inline constexpr double BELT_BRIM_\w+_TILT_DEG\s*=.*?;", hpp))
active = re.sub(r"#if 0.*?#endif|//[^\n]*|/\*.*?\*/", "", body, flags=re.S)
inputs = {k: t for t, k in re.findall(r'(?:option<ConfigOption|opt_)(\w+(?:<\w+>)?)>*\("([^"]+)"', active)}
types.append(re.search(r"static std::string get_bed_temp_1st_layer_key\(.*?\n\}", hpp, re.S)[0])
inputs.update(
    seam_slope_start_height="float",
    z_hop_types="enum<ZHopType>",
    initial_layer_fan_speed="int",
    imex_gantry_count="int",
    imex_tool_layout="enum<ImexToolLayout>",
)
for key in re.findall(r'"(\w+_filament(?:_id)?)"', active):
    if key.endswith("_id") or key in (
        "support_filament",
        "support_interface_filament",
        "wipe_tower_filament",
    ):
        inputs[key] = "int"
rng = random.Random(255)


def value(t):
    if "<" in t:
        return rng.randrange(limits[t.split("<")[1][:-1]])
    if t.lower().startswith(("bool", "string")):
        return rng.randrange(2)
    if t.lower().startswith("int"):
        return rng.choice([0, 1, 2, 5])
    return rng.choice([0, 0.25, 0.5, 1, 2, 85, 90, 100])


rows = [" ".join(inputs) + " -"]
for _ in range(4096):
    rows.append(" ".join(str(value(t)) for t in ["bool"] * 6 + list(inputs.values())))
data = "\n".join(rows) + "\n"
with tempfile.TemporaryDirectory() as d:
    p = Path(d)
    (p / "types.inc").write_text("\n".join(types))
    (p / "body.inc").write_text(body)
    subprocess.run(["c++", "-std=c++17", "-I", d, "oracle/gui/toggles.cpp", "-o", p / "ref"], check=True)
    deps = Path(os.getenv("CARGO_TARGET_DIR", "target")) / "release/deps"
    subprocess.run(
        [
            "rustc",
            "-O",
            "--edition=2024",
            "-L",
            f"dependency={deps}",
            "--extern",
            f"orca_config={next(deps.glob('liborca_config-*.rlib'))}",
            "oracle/gui/toggles.rs",
            "-o",
            p / "rust",
        ],
        check=True,
    )

    def run(exe):
        return subprocess.check_output([p / exe], input=data, text=True).splitlines()

    expected, actual = run("ref"), run("rust")
    checked = set()
    for i, (a, b) in enumerate(zip(expected, actual, strict=True)):
        if a.split() != b.split():
            raise SystemExit(f"case {i}: {set(a.split()) ^ set(b.split())}")
        checked.update(v.split("=")[0] for v in a.split())
    print(len(actual), "configs matched,", len(checked), "distinct row, control and correction keys")
