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
if [[ $output -nt $source && $output -nt $0 ]]; then exit; fi
mkdir -p "$(dirname "$output")"
docker run --rm -i --label agent.task="${ORCA_AGENT_TASK:-orcaslicer-rs}" -u "$(id -u):$(id -g)" -v "$build:$inside:ro" \
    -v "$(dirname "$source"):/oracle:ro" -v "$(dirname "$output"):/out" -w "$inside/build" \
    -e SOURCE="$(basename "$source")" -e OUTPUT="$(basename "$output")" "$image" python3 - <<'EOF'
import os, shlex, subprocess
commands = subprocess.run(["ninja", "-f", "build-Release.ninja", "-t", "commands", "libslic3r_tests"], check=True, capture_output=True, text=True).stdout
commands = commands.splitlines()
source, output = os.environ["SOURCE"], "/out/" + os.environ["OUTPUT"]
unit = next(c for c in commands if c.endswith("test_clipper_utils.cpp"))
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
subprocess.run(flags + ["-iquote", "../src/libslic3r", "-w", "-c", "/oracle/" + source, "-o", output + ".o"], check=True)
link = shlex.split(next(c for c in reversed(commands) if " -o tests/libslic3r/Release/libslic3r_tests " in c).split("&&")[1])
own = [a for a in link if a.startswith("tests/libslic3r/CMakeFiles/")]
drop = set(own) | {a for a in link if "Catch2" in a or "dependency-file" in a or a == "-Xlinker"}
link = [a for a in link if a not in drop]
link[link.index("-o") + 1] = output
link.insert(link.index("-o"), output + ".o")
subprocess.run(link, check=True)
os.remove(output + ".o")
EOF
