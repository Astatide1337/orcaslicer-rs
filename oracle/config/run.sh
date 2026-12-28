#!/usr/bin/env bash
# Compares crates/config with the reference: seeded requests, then every
# profile that ships with the reference, loaded and saved.
#   run.sh            compare
#   run.sh generate   also regenerate the Rust definitions and test fixtures
set -euo pipefail
cd "$(dirname "$0")/../.."
ref=${ORCA_REFERENCE:-"$HOME/.local/share/orcaslicer-rs/reference"}
# Objects are kept here so that later runs only compile what changed.
work=${ORCA_ORACLE_CACHE:-"$HOME/.cache/orcaslicer-rs/oracle-config"}
image=orca-rs-config-oracle
mkdir -p "$work"
docker build -q -t "$image" --label agent.task=orcaslicer-rs - <oracle/config/Dockerfile >/dev/null
in_container() {
    docker run --rm -u "$(id -u):$(id -g)" -v "$ref:/ref:ro" -v "$PWD/oracle/config:/oracle:ro" -v "$work:/work" -w /work "$image" bash "$@"
}
in_container /oracle/build.sh
defs=$work/defs.jsonl
in_container -c './dump_defs > defs.jsonl'
sources=$ref/src/libslic3r
if [[ ${1:-} == generate ]]; then
    python3 oracle/config/generate.py "$defs" "$sources" crates/config/src
    cargo fmt -p orca-config
fi
python3 oracle/config/cases.py "$defs" "$sources/PrintConfig.cpp" >"$work/requests"
find "$ref/resources/profiles" -name '*.json' | sort | sed "s#^$ref\(.*\)#{\"json_file\":\"/ref\1\",\"save\":true}#" >"$work/profiles"
cargo build -q --release -p orca-config --example replay --example operations
replay=${CARGO_TARGET_DIR:-target}/release/examples/replay
rm -f "$work"/part.*
split -n l/8 -d -a1 "$work/requests" "$work/part.r"
split -n l/8 -d -a1 "$work/profiles" "$work/part.p"
in_container -c 'for p in part.??; do ./replay <$p >$p.cpp & done; for job in $(jobs -p); do wait $job; done'
python3 - >"$work/rows" <<'EOF'
import random
rng = random.Random(1)
nil = 2147483647
for i in range(30000):
    print(i % 15, *(rng.choice([0, 1, 2, 3, nil]) for _ in range(8)), *(rng.randint(-1, 1) for _ in range(2)))
EOF
in_container -c './operations <rows >operations.cpp.out'
"${replay%replay}operations" <"$work/rows" >"$work/operations.rust.out"
status=0
cmp "$work/operations.cpp.out" "$work/operations.rust.out" || status=1
for p in "$work"/part.??; do
    sed "s#/ref/#$ref/#" "$p" | "$replay" | sed "s#$ref/#/ref/#" >"$p.rust" &
done
for job in $(jobs -p); do wait "$job"; done
for p in "$work"/part.??; do cmp "$p.cpp" "$p.rust" || status=1; done
echo "$(cat "$work"/part.??.cpp | grep -c '^request ') requests, status $status"
if [[ ${1:-} == generate ]]; then
    # Every sixth seeded request, for cargo test.
    cat "$work"/part.r?.cpp | awk '/^request /{keep = n++ % 6 == 0} keep' >crates/config/tests/replay.txt
fi
exit $status
