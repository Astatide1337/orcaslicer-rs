#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
work=$(mktemp -d "${TMPDIR:-/tmp}/arrange-step.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
image=orcaslicer-linux-builder:ubuntu-24.04--cmake-4.3.0--29a79aed3ee8
cores=$(python3 -c 'import os; print(",".join(map(str, sorted(os.sched_getaffinity(0))[:3])))')
ORCA_REFERENCE_IMAGE="$image" oracle/reference_program.sh oracle/arrange/step.cpp "$work/step"
cargo build --release -j3 -p orca-plates --example arrange_step
export RAYON_NUM_THREADS=3
ulimit -v 8000000
if (($# == 0)); then set -- 831 989; fi
python3 oracle/arrange/step.py "$@" >"$work/input"
# Real CLI contours from seed 1 cases 3, 4, 11, 21, 32, 38, plus 712/20, 712/23 and 714/22, and `export_3mf.py project 5` case 34.
# The last nine are reduced from `contours.py 1 300`.
awk -F '\t' '/^-5 / {print $1}' oracle/arrange/step.txt >>"$work/input"
taskset -c "$cores" "$work/step" <"$work/input" | grep '^RESULT' >"$work/ref"
docker run --rm --label agent.task=orcaslicer-rs --cpuset-cpus="$cores" -v "$work:/work:ro" "$image" \
    bash -ec 'ulimit -v 8000000; ldd --version | head -1 >&2; /work/step </work/input' | grep '^RESULT' >"$work/ubuntu"
cmp "$work/ref" "$work/ubuntu"
taskset -c "$cores" "${CARGO_TARGET_DIR:-target}/release/examples/arrange_step" <"$work/input" >"$work/rust"
diff -U0 "$work/ref" "$work/rust"
if [[ $* == "831 989" ]]; then paste "$work/input" "$work/ref" | cmp oracle/arrange/step.txt -; fi
wc -l "$work/rust"
