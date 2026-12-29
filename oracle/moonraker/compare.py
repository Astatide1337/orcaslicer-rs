"""Compare status payloads with exact definitions from MoonrakerPrinterAgent.cpp."""
import json
import os
from pathlib import Path
import random
import subprocess
import sys

HERE = Path(__file__).resolve().parent


def main():
    scratch, rust = map(Path, sys.argv[1:3])
    scratch.mkdir(parents=True, exist_ok=True)
    path = Path.home() / ".local/share/orcaslicer-rs/reference/src/slic3r/Utils/MoonrakerPrinterAgent.cpp"
    source = path.read_text()
    functions = [("std::string map_moonraker_state", "Slic3r::Http::ProgressFn cancel_when"),
                 ("void MoonrakerPrinterAgent::update_status_cache", "void MoonrakerPrinterAgent::dispatch_message")]
    cpp = scratch / "moonraker.cpp"
    cpp.write_text((HERE / "main.cpp").read_text() +
                   "".join(source[source.index(a):source.index(b)] for a, b in functions))
    binary = scratch / "moonraker-cpp"
    subprocess.run(["oracle/reference_program.sh", str(cpp), str(binary)],
                   env=dict(os.environ, ORCA_AGENT_TASK="moonraker-agent", ORCA_REFERENCE_WX="1"), check=True)
    seed = 255
    rng = random.Random(seed)
    cases = [dict(objects=[], storage=False, updates=[])]
    for state in ["printing", "paused", "complete", "error", "cancelled", "standby", "PRINTING", "unknown"]:
        for _ in range(32):
            objects = rng.sample(["fan", "probe", "bed_mesh", "extruder", "heater_bed"], rng.randrange(6))
            updates = [{"print_stats": {"state": state, "filename": rng.choice(["test.gcode", 3, None]),
                                        "total_duration": rng.uniform(-5, 4000)},
                        rng.choice(["extruder", "extruder1"]): {"temperature": rng.uniform(0, 350), "target": 218},
                        "heater_bed": {"temperature": rng.uniform(0, 110)},
                        "fan": {rng.choice(["power", "speed"]): rng.choice([0.3, 255.8, 0.5, -1, 1.0])}},
                       {"print_stats": {"print_duration": rng.uniform(-5, 4000)},
                        "virtual_sdcard": {"progress": rng.uniform(-0.3, 1.3)},
                        "toolhead": {"homed_axes": rng.choice(["xyz", "XY", "XZ", "XYZ", ""])}}]
            cases.append(dict(objects=objects, storage=rng.choice([True, False]), updates=updates))
    payload = "".join(json.dumps(case) + "\n" for case in cases)
    results = [list(map(json.loads, subprocess.check_output([exe], input=payload, text=True).splitlines()))
               for exe in (binary, rust)]
    assert len(results[0]) == len(results[1]) == len(cases)
    for case, original, port in zip(cases, *results):
        assert original == port, (case, original, port)
    print(f"Moonraker status payloads: {len(cases)}/{len(cases)} identical (seed {seed}, timestamp excluded)")


if __name__ == "__main__":
    main()
