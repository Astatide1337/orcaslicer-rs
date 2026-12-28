#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
ref=${ORCA_REFERENCE:-"$HOME/.local/share/orcaslicer-rs/reference"}
work=${ORCA_ORACLE_CACHE:-$(mktemp -d)}
if [[ -z ${ORCA_ORACLE_CACHE:-} ]]; then trap 'rm -rf "$work"' EXIT; fi
mkdir -p "$work"
image=$(docker build -q --label agent.task=placeholder-$$ - <oracle/config/Dockerfile)
cleanup() {
    docker image rm "$image" >/dev/null
    if [[ -z ${ORCA_ORACLE_CACHE:-} ]]; then rm -rf "$work"; fi
}
trap cleanup EXIT
inside() {
 docker run --rm --label agent.task=placeholder-$$ --cpus=6 -u "$(id -u):$(id -g)" -v "$ref:/ref:ro" -v "$PWD/oracle/config:/oracle:ro" -v "$PWD/oracle/placeholder:/ph:ro" -v "$work:/work" -w /work "$image" bash -c "$1"
}
inside 'ORCA_JOBS=6 source /oracle/build.sh
compile "$src/PlaceholderParser.cpp"
# Only the extrusion width functions are needed. Print.hpp pulls in STEP.
sed "4d;133,\$d" "$src/Flow.cpp" >Flow.new
echo "}" >>Flow.new
cmp -s Flow.new Flow.cpp || mv Flow.new Flow.cpp
compile Flow.cpp
compile /ph/placeholder.cpp
clang++ placeholder.o PlaceholderParser.o Flow.o "${common[@]/%/.o}" -o placeholder -no-pie -Wl,--unresolved-symbols=ignore-all "${libs[@]}" -lboost_regex'
python3 oracle/placeholder/cases.py "$ref" >"$work/in"
# Keep dependent requests together. Only profile rows are independent.
python3 - "$work" <<'PYTHON'
import pathlib, sys
root = pathlib.Path(sys.argv[1])
with (root / 'in').open() as src:
    rows = src.readlines()
first = next(i for i, row in enumerate(rows) if '"profile":' in row)
for n in range(4):
    start = 0 if n == 0 else first + (len(rows)-first)*n//4
    end = first + (len(rows)-first)*(n+1)//4
    (root / f'part{n}').write_text(''.join(rows[start:end]))
PYTHON
inside 'set -e
for i in 0 1 2 3; do ./placeholder <part$i >cpp$i & pids[$i]=$!; done
for pid in "${pids[@]}"; do wait "$pid"; done
cat cpp{0..3} >cpp'

cargo build -j 6 -q -p orca-config --example placeholder
for i in 0 1 2 3; do
    "${CARGO_TARGET_DIR:-target}/debug/examples/placeholder" <"$work/part$i" >"$work/rust$i" &
    pids[$i]=$!
done
for pid in "${pids[@]}"; do wait "$pid"; done
cat "$work"/rust{0..3} >"$work/rust"
wc -l "$work/in"
cmp "$work/cpp" "$work/rust"
if [[ ${1:-} == generate ]]; then
    python3 - "$work" >crates/config/tests/placeholder.jsonl <<'PYTHON'
import json, pathlib, sys
root = pathlib.Path(sys.argv[1])
with (root/'in').open() as requests, (root/'cpp').open() as results:
    for i, (r, answer) in enumerate(zip(requests, results, strict=True)):
        if '"profile":' not in r and (i < 404 or i % 43 == 0):
            print(json.dumps([json.loads(r), json.loads(answer)], separators=(',', ':')))
PYTHON
fi
