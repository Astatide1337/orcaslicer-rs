#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
root=$PWD
ref=${ORCA_REFERENCE:-$HOME/.local/share/orcaslicer-rs/reference}
work=$(mktemp -d "${TMPDIR:-/tmp}/slice-ex.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
oracle/reference_program.sh oracle/geometry/slice_ex.cpp "$work/reference"
cargo build --release -p orca-mesh --example slice_replay
cd "$work"
python3 "$root/oracle/mesh/cases.py" "$ref" >input
touch stlexp
python3 "$root/oracle/mesh/slice_cases.py" | python3 "$root/oracle/geometry/slice_ex.py" >cases
./reference <cases >expected
"$root/target/release/examples/slice_replay" ex <cases >actual
cmp expected actual
echo "cmp passed for $(wc -l <cases) filled slices ($(awk '{n+=$3} END{print n}' cases) planes)"
./reference projection <cases >expected
"$root/target/release/examples/slice_replay" projection <cases >actual
cmp expected actual
echo "cmp passed for $(wc -l <cases) projections"
if [[ ${1:-} == --benchmark ]]; then
    python3 "$root/oracle/geometry/slice_ex.py" --benchmark <cases >large
    echo 'C++ seconds'
    BENCH=1 ./reference <large >expected
    echo 'Rust seconds'
    BENCH=1 "$root/target/release/examples/slice_replay" ex <large >actual
    cmp expected actual
fi
