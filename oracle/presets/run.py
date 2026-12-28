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
for label, exe in [("cpp", cpp), ("rust", rust)]:
    start = time.monotonic()
    subprocess.run([exe, root/"home", root/label, profiles, *vendors], check=True)
    print(label, len(vendors), time.monotonic()-start, flush=True)
subprocess.run(["cmp", root/"cpp", root/"rust"], check=True)
