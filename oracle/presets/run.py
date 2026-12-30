"""Run after building main with oracle/reference_program.sh and the release presets_replay example."""
import os, sys; sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')); import limit
import json
import random
import zipfile
import os
import resource
import subprocess
import sys
import time
from pathlib import Path

root = Path(sys.argv[1])
profiles = Path.home() / ".local/share/orcaslicer-rs/reference/resources/profiles"
vendors = sorted(p.stem for p in profiles.glob("*.json") if p.stem != "blacklist")
cpp = Path(os.environ.get("ORCA_PRESETS_ORACLE", Path.home() / ".cache/orcaslicer-rs/presets/main"))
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
    for suffix in ("json", "info"):
        file = f"test-{i}.{suffix}"
        if (root/"home"/"saved-cpp"/file).read_bytes() != (root/"home"/"saved-rust"/file).read_bytes():
            raise ValueError(("save_current_preset bytes", file))

# Each writer reads the other writer's file, including a stable ID provided as input.
for source in [{}, {"legacy_networking": True, "angle_defletion":"1.7","main_frame_pos":"3"},
               {"installed_networking": True,"use_inches":"1"}, {"linear_deflection":"","linear_defletion":"0.01"}]:
    source["slicer_uuid"]="00112233-4455-4677-8899-000011112222"
    outputs=[]
    for first, second in [(cpp,rust),(rust,cpp)]:
        path=root/"home"/"OrcaSlicer.conf"
        path.write_text(json.dumps({
            "app": source, "extras": {"physical_printer": "X"}, "presets": {"filaments": ["A","B"]},
            "models": [{"vendor": "Z", "model": "Q", "nozzle_diameter": "0.8;0.4;0.8"}],
            "filaments": ["Q","A","Q"],
            "orca_presets": [{"machine":"Z","x":1},{"machine":"A","flag":False}],
        }))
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

for ext in ("json","zip","orca_printer","orca_filament"):
    folder=root/ext
    folder.mkdir(exist_ok=True)
    path=folder/("interchange."+ext)
    subprocess.run([rust,folder,folder/"init",path],check=True)
    subprocess.run([cpp,folder,folder/"import",path],check=True)
    subprocess.run([rust,folder,folder/"reload",folder/"returned.json"],check=True)
    if (folder/"import").read_bytes()!=(folder/"reload").read_bytes() or json.loads((folder/"import").read_bytes())!=["17.25","PETG"]:
        raise ValueError(("interchange",ext))
    # Give both importers the same UUID and timestamp instead of generating them independently.
    # The original export above exercises legacy bundle_id-only manifests too.
    if ext.startswith("orca_"):
        fixed = folder / ("fixed-interchange." + ext)
        with zipfile.ZipFile(path) as src, zipfile.ZipFile(fixed, "w") as dst:
            for member in src.namelist():
                data = src.read(member)
                if member == "bundle_structure.json":
                    data = json.dumps(dict(json.loads(data), id="c9137d04-fd66-417e-a74e-21869387a709",
                                           imported_time=1712345678))
                dst.writestr(member, data)
        path = fixed
    trees = []
    for writer, label in [(cpp, "original"), (rust, "port")]:
        home = folder / label
        home.mkdir(exist_ok=True)
        subprocess.run([writer,home,home/"save",path], env=dict(os.environ,INSTALL_PRESETS="1"),check=True)
        user = home / "user/default"
        trees.append({p.relative_to(user):p.read_bytes() for p in user.rglob("*") if p.is_file()})
        for reader, result in [(cpp,"cpp"),(rust,"rust")]:
            subprocess.run([reader,home,home/result,"installed"],check=True)
        if not (home/"cpp").stat().st_size:
            raise ValueError(("missing installed preset", ext, label))
        subprocess.run(["cmp",home/"cpp",home/"rust"],check=True)
    if trees[0] != trees[1]:
        raise ValueError(("installed files differ",ext,trees[0].keys(),trees[1].keys()))
    # A preset without a parent gets its printer from the name, and the window writes it back.
    lists=[]
    for exe, label in [(cpp,"cpp"),(rust,"rust")]:
        home=folder/("complete-"+label)
        for name, extra in (("Mine @Acme",{}),("_x@Y 0.4@z",{}),("None@",{}),("Set @Acme",{"compatible_printers":["Other"]})):
            file=home/"user/default/filament"/(name+".json")
            file.parent.mkdir(parents=True,exist_ok=True)
            file.write_text(json.dumps({"name":name,"version":"2.4.1","from":"User","filament_settings_id":[name],"filament_cost":["3"],**extra}))
        subprocess.run([exe,home,home/"list","installed"],env=dict(os.environ,COMPLETE_FILES="1"),check=True)
        lists.append({p.relative_to(home):p.read_bytes() for p in home.rglob("*") if p.suffix in ("",".json",".info") and p.is_file()})
    if lists[0]!=lists[1]:
        raise ValueError(("completed files differ",[k for k in lists[0] if lists[0].get(k)!=lists[1].get(k)]))
print("completed files identical")
print("4 Rust exports imported by C++ and reloaded from C++ JSON")
print("4 installation trees and 8 installed preset cross-reads identical")

for mult in ("0.5","0","1.3","1"):
    path=root/"test.gcode"
    path.write_text("; generated by OrcaSlicer 2.5.5\n; CONFIG_BLOCK_START\n"+
        "; wall_loops = 4\n"*80+
        "; filament_colour = #123456;#ABCDEF\n; filament_diameter = 1.75,1.75\n"+
        "; flush_volumes_matrix = 0,103,210,0\n; flush_multiplier = "+mult+"\n; CONFIG_BLOCK_END\n")
    for label,exe in [("cpp",cpp),("rust",rust)]:
        subprocess.run([exe,root/"home",root/(label+".gcode.json"),path],check=True)
    subprocess.run(["cmp",root/"cpp.gcode.json",root/"rust.gcode.json"],check=True)
print("4 G-code settings blocks identical")
