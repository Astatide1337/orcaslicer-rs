#!/usr/bin/env bash
# Compares the macro language with PlaceholderParser.cpp on the calls of upstream's
# tests, the G-code of every bundled profile and random texts.
#   run.sh [first seed]     compare
#   run.sh generate         also store the fixtures of cargo test
set -euo pipefail
cd "$(dirname "$0")/../.."
work=${ORCA_ORACLE_CACHE:-"$HOME/.cache/orcaslicer-rs"}/placeholder
oracle/reference_program.sh oracle/placeholder/placeholder.cpp "$work/reference"
cargo build -q --release -p orca-config --example placeholder
replay=${CARGO_TARGET_DIR:-target}/release/examples/placeholder
export TZ=UTC
fixtures=
if [[ ${1:-} == generate ]]; then fixtures=1; shift; fi
first=${1:-1}
rm -f "$work"/part*
python3 oracle/placeholder/cases.py "${ORCA_REFERENCE:-"$HOME/.local/share/orcaslicer-rs/reference"}" >"$work/corpus"
# Requests that continue the one before stay together. Those of profiles are independent.
grep -v '"profile":' "$work/corpus" >"$work/part0"
grep '"profile":' "$work/corpus" | split -n r/3 - "$work/part-profile-"
for i in 0 1 2 3; do python3 oracle/placeholder/fuzz.py $((first + i)) 4000 >"$work/part-random-$i"; done
compare() {
    set -e
    # A text may ask for a vector of any size.
    ulimit -v 4000000
    "$2" <"$1" >"${1/part/cpp}"
    "$3" <"$1" >"${1/part/rust}"
    # The wording of what is wrong with a regular expression is the library's own.
    wording='s/(Regular expression compilation failed: ).*[.]?\\n/\1/'
    cmp <(sed -E "$wording" "${1/part/cpp}") <(sed -E "$wording" "${1/part/rust}")
}
export -f compare
printf '%s\n' "$work"/part* | xargs -P5 -I{} bash -c 'compare {} "$0" "$1"' "$work/reference" "$replay" && status=0 || status=1
echo "$(cat "$work"/part* | wc -l) requests, status $status"
if [[ -n $fixtures ]]; then
    python3 - "$work" >crates/config/tests/placeholder.jsonl <<'EOF'
import json, pathlib, sys
root = pathlib.Path(sys.argv[1])
for part, keep in (("0", lambda i: i < 404 or i % 43 == 0), ("-random-0", lambda i: i < 500)):
    with (root / f"part{part}").open() as requests, (root / f"cpp{part}").open() as answers:
        for i, (request, answer) in enumerate(zip(requests, answers, strict=True)):
            if keep(i):
                print(json.dumps([json.loads(request), json.loads(answer)], separators=(",", ":")))
EOF
fi
exit $status
