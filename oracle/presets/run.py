"""Run after building main with oracle/reference_program.sh and the release presets_replay example."""
import os
import resource
import subprocess
import sys
import time
from pathlib import Path

root = Path(sys.argv[1])
profiles = Path.home() / ".local/share/orcaslicer-rs/reference/resources/profiles"
vendors = sorted(p.stem for p in profiles.glob("*.json") if p.stem != "blacklist")
cpp = Path.home() / ".cache/orcaslicer-rs/presets/main"
rust = Path("target/release/examples/presets_replay")
os.environ["HOME"] = str(root / "home")
(root / "home").mkdir(parents=True, exist_ok=True)
resource.setrlimit(resource.RLIMIT_AS, (4000000*1024, 4000000*1024))
import json
import random
seed, count = map(int, sys.argv[2:4])
rng = random.Random(seed)
names = {k: [] for k in ("machine","filament","process")}
for vendor in vendors:
    index = json.loads((profiles/(vendor+".json")).read_text(encoding="utf-8-sig"))
    for kind, options in names.items():
        for item in index.get(kind+"_list", []):
            preset=json.loads((profiles/vendor/item["sub_path"]).read_text(encoding="utf-8-sig"))
            if preset.get("instantiation")=="true":
                options.append(preset["name"])
requests = []
for i in range(count):
    row=[rng.choice(opts) for opts in names.values()] + [rng.randrange(1,16)]
    if i%5==0:
        row.append("test-"+str(i))
    requests.append(json.dumps(row))
data=("\n".join(requests)+"\n").encode()
(root/"cases").write_bytes(data)
for label, exe in [("prepare",rust),("cpp", cpp), ("rust", rust)]:
    start = time.monotonic()
    env = os.environ.copy()
    if label=="prepare":
        env["PREPARE"]="1"
    subprocess.run([exe, root/"home", root/label, profiles, *vendors], input=data, env=env,check=True)
    print(label, len(vendors), seed,count,time.monotonic()-start, flush=True)
subprocess.run(["cmp", root/"cpp", root/"rust"], check=True)
