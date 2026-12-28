#!/usr/bin/env bash
# run.sh [seed ...] compares all operations. 'generate' also refreshes cargo test data.
set -euo pipefail
cd "$(dirname "$0")/../.."
build=${ORCA_REFERENCE_BUILD:-"$HOME/.local/share/orcaslicer-rs/refbuild"}/deps/build
work=$(mktemp -d "${TMPDIR:-/tmp}/agent-orcaregex.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
export CARGO_BUILD_JOBS=3
g++ -std=c++17 -O2 -I"$build/OrcaSlicer_dep/usr/local/include" oracle/regex/main.cpp -o "$work/reference"
cargo build -q --release -p orca-regex --example regex
rust=${CARGO_TARGET_DIR:-target}/release/examples/regex
ulimit -v 4000000
compare() {
    python3 oracle/regex/cases.py "$@" >"$work/in"
    "$work/reference" <"$work/in" >"$work/cpp"
    "$rust" <"$work/in" >"$work/out"
    cmp "$work/cpp" "$work/out"
    echo "$1: $(wc -l <"$work/in") identical"
}
compare tables "$build/dep_Boost-prefix/src/dep_Boost/libs/regex/test/regress"
if [[ ${1:-} == generate ]]; then
    paste "$work/in" "$work/cpp" >crates/regex/tests/boost.txt
    generate=yes
    shift
fi
compare recursion
if [[ ${generate:-} == yes ]]; then
    paste "$work/in" "$work/cpp" | awk 'length($2) <= 16' >crates/regex/tests/recursion.txt
fi
compare boundaries
compare bytes
compare noise
for seed in "${@:-922}"; do compare "$seed" 210000; done
echo "One million printer-model matches, count and seconds"
"$work/reference" bench
"$rust" bench
