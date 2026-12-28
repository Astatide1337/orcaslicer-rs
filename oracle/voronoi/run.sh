#!/usr/bin/env bash
# BOOST_ROOT must contain boost/version.hpp and the other 1.84.0 headers.
# Each line contains N M, then N point pairs, then M directed endpoint pairs.
set -euo pipefail
cd "$(dirname "$0")/../.."
BOOST_ROOT=${BOOST_ROOT:-"$HOME/.local/share/orcaslicer-rs/refbuild/deps/build/OrcaSlicer_dep/usr/local/include"}
tmp=$(mktemp -d "${TMPDIR:-/tmp}/voronoi.XXXXXXXX")
trap 'rm -r "$tmp"' EXIT
clang++ -O3 -std=c++17 -I"$BOOST_ROOT" oracle/voronoi/main.cpp -o "$tmp/reference"
cargo build --release -j6 -p orca-voronoi --example voronoi_replay
rust="${CARGO_TARGET_DIR:-target}/release/examples/voronoi_replay"
python3 oracle/voronoi/generate.py 100000 > "$tmp/input"
"$tmp/reference" < "$tmp/input" > "$tmp/expected" &
pid=$!
"$rust" < "$tmp/input" > "$tmp/actual"
wait "$pid"
cmp "$tmp/expected" "$tmp/actual"
test "$(wc -l < "$tmp/expected")" = 100000
echo "100000 cases, zero mismatches"
if [[ ${1:-} == --fixtures ]]; then
    paste "$tmp/input" "$tmp/expected" | sed -n '1,100p' > crates/voronoi/tests/fixtures.tsv
fi
python3 oracle/voronoi/generate.py bench > "$tmp/large"
echo '50000 points, half-edges and build seconds (C++)'
"$tmp/reference" bench < "$tmp/large"
echo '50000 points, half-edges and build seconds (Rust)'
"$rust" bench < "$tmp/large"
