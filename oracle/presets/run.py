"""Run after building main with oracle/reference_program.sh and the release presets_replay example."""
import json
import random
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
    if i%3==1:
        if len(row)==4: row.append(None)
        row.append(rng.choices(names["filament"],k=rng.randrange(1,4)))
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

for i in range(0,count,5):
    filename=f"test-{i}.json"
    if (root/"home"/"cpp"/filename).read_bytes()!=(root/"home"/"rust"/filename).read_bytes():
        raise ValueError(("preset bytes",filename))

# Each writer reads the other writer's file, including a stable ID provided as input.
for source in [{}, {"legacy_networking": True, "angle_defletion":"1.7","main_frame_pos":"3"},
               {"installed_networking": True,"use_inches":"1"}, {"linear_deflection":"","linear_defletion":"0.01"}]:
    source["slicer_uuid"]="00112233-4455-4677-8899-000011112222"
    outputs=[]
    for first, second in [(cpp,rust),(rust,cpp)]:
        path=root/"home"/"OrcaSlicer.conf"
        path.write_text(json.dumps({"app":source, "extras":{"physical_printer":"X"}, "presets":{"filaments":["A","B"]}}))
        for exe in (first,second):
            subprocess.run([exe,root/"home",root/"settings"],check=True)
            outputs.append(path.read_bytes())
    if len(set(outputs))!=1:
        raise ValueError(("settings mismatch",source))
for data in [b'{',b'{"name":42}',b'{"inherits":[]}',b'{"wall_loops":"bad"}',b'{}',b'{"wall_loops":"7"}',b'{"type":true}',b'{"name":null}',b'{"version":false}']:
    (root/"input.json").write_bytes(data)
    for label,exe in [("cpp",cpp),("rust",rust)]:
        subprocess.run([exe,root/"home",root/(label+".result"),root/"input.json"],check=True)
    if (root/"cpp.result").read_bytes()!=(root/"rust.result").read_bytes():
        raise ValueError(("config load mismatch",data))
print("4 editor settings cross-reads and 9 JSON load results identical")
