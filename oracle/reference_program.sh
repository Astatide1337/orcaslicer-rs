#!/usr/bin/env bash
# Builds a C++ program against the complete libslic3r of the reference build:
#   oracle/reference_program.sh oracle/clip/main.cpp <output>
# It uses the compiler, flags and libraries of the reference's own test program,
# so scripts/reference.sh has to have built the reference first. Rebuilds only
# when the source changed.
set -euo pipefail
source=$(realpath "$1") output=$(realpath -m "$2")
build=${ORCA_REFERENCE_BUILD:-"$HOME/.local/share/orcaslicer-rs/refbuild"}
image=${ORCA_REFERENCE_IMAGE:-$(docker images --format '{{.Repository}}:{{.Tag}}' orcaslicer-linux-builder | head -1)}
inside=/__w/OrcaSlicer/OrcaSlicer
if [[ -z ${ORCA_REFERENCE_UTILS:-} && $output -nt $source && $output -nt $0 ]]; then exit; fi
mkdir -p "$(dirname "$output")"
limits=()
if [[ -n ${ORCA_REFERENCE_UTILS:-} || ${ORCA_AGENT_TASK:-} == hosts || ${ORCA_AGENT_TASK:-} == i18n || ${ORCA_AGENT_TASK:-} == formats ]]; then limits=(--network none --memory 4g --cpus 2); fi
if [[ -n ${ORCA_REFERENCE_CORES:-} ]]; then limits+=(--cpuset-cpus "$ORCA_REFERENCE_CORES"); fi
docker run --rm -i "${limits[@]}" --label agent.task="${ORCA_AGENT_TASK:-orcaslicer-rs}" -u "$(id -u):$(id -g)" -v "$build:$inside:ro" \
    -v "$(dirname "$source"):/oracle:ro" -v "$(dirname "$output"):/out" -w "$inside/build" \
    -e ORCA_REFERENCE_WX -e ORCA_REFERENCE_UTILS -e ORCA_REFERENCE_ORACLE_UNITS -e SOURCE="$(basename "$source")" -e OUTPUT="$(basename "$output")" "$image" python3 - <<'EOF'
import os, re, shlex, subprocess
utils = os.environ.get("ORCA_REFERENCE_UTILS", "").split()
wx = bool(utils) or bool(os.environ.get("ORCA_REFERENCE_WX"))
suite = "slic3rutils" if wx else "libslic3r"
commands = subprocess.run(["ninja", "-f", "build-Release.ninja", "-t", "commands", f"{suite}_tests"], check=True, capture_output=True, text=True).stdout
commands = commands.splitlines()
source, output = os.environ["SOURCE"], "/out/" + os.environ["OUTPUT"]
unit = next(c for c in commands if c.endswith("/Utils/Http.cpp" if wx else "test_clipper_utils.cpp"))
flags, skip = [], 0
args = shlex.split(unit)
for i, arg in enumerate(args):
    if skip:
        skip -= 1
    elif args[i:i + 2] == ["-Xclang", "-include-pch"] or args[i:i + 2] == ["-Xclang", "-include"]:
        skip = 3
    elif arg in ("-o", "-MF", "-MT", "-c"):
        skip = 1
    elif arg not in ("-MD", "-Werror", "-Winvalid-pch", "-fpch-instantiate-templates"):
        flags.append(arg)
units = ["/oracle/" + source]
if wx:
    if any(not re.fullmatch(r"[A-Za-z0-9_]+", name) for name in utils):
        raise ValueError("Expected reference Utils source names")
    units += ["../src/slic3r/Utils/" + name + ".cpp" for name in utils]
    extras = os.environ.get("ORCA_REFERENCE_ORACLE_UNITS", "").split()
    if any(not re.fullmatch(r"[A-Za-z0-9_]+[.]cpp", name) for name in extras):
        raise ValueError("Expected oracle source names")
    units += ["/oracle/" + name for name in extras]
    flags += ["-ffunction-sections", "-fdata-sections", "-O1"]
objects = []
for index, unit in enumerate(units):
    obj = f"{output}.{index}.o"
    overlay = ["-iquote", "/oracle/stubs"] if utils and unit.endswith("/OctoPrint.cpp") else []
    subprocess.run(flags[:1] + overlay + flags[1:] + ["-iquote", "../src/libslic3r", "-w", "-c", unit, "-o", obj], check=True)
    objects.append(obj)
link = shlex.split(next(c for c in reversed(commands) if f" -o tests/{suite}/Release/{suite}_tests " in c).split("&&")[1])
own = [a for a in link if a.startswith(f"tests/{suite}/CMakeFiles/")]
drop = set(own) | {a for a in link if "Catch2" in a or "dependency-file" in a or a == "-Xlinker"}
link = [a for a in link if a not in drop]
link[link.index("-o") + 1] = output
if wx:
    link.remove("src/slic3r/Release/liblibslic3r_gui.a")
    link.insert(1, "-Wl,--as-needed,--gc-sections,--threads=2")
link[link.index("-o"):link.index("-o")] = objects
subprocess.run(link, check=True)
for obj in objects:
    os.remove(obj)
EOF
