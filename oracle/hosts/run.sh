#!/usr/bin/env bash
# Compare pinned C++ hosts and Rust inside a network namespace with only loopback.
set -euo pipefail
cd "$(dirname "$0")/../.."
export CARGO_BUILD_JOBS=2 CARGO_NET_OFFLINE=true TZ=UTC
work=$(mktemp -d "${TMPDIR:-/tmp}/agent-hosts-oracle.XXXXXXXX")
trap 'rm -r -- "$work"' EXIT
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$work/target}"
export ORCA_REFERENCE_BUILD="${ORCA_REFERENCE_BUILD:-$HOME/.local/share/orcaslicer-rs/refbuild}"
export ORCA_REFERENCE_IMAGE="${ORCA_REFERENCE_IMAGE:-$(docker images --format '{{.Repository}}:{{.Tag}}' orcaslicer-linux-builder | head -1)}"
export ORCA_AGENT_TASK=hosts
export ORCA_REFERENCE_CORES=$(python3 -c 'import os; print(",".join(map(str, sorted(os.sched_getaffinity(0))[:2])))')
main=oracle/hosts/main.cpp
export ORCA_REFERENCE_UTILS='Http PrintHost OctoPrint Moonraker AstroBox Repetier Duet ESP3D Obico FlashAir MKS TCPConsole Bonjour Flashforge'
args=("$@")
record=0
for option in "$@"; do
    case "$option" in
        --record)
            record=1
            ;;
        --advanced)
            main="$work/source/advanced.cpp"
            mkdir -p "$work/source"
            cp oracle/hosts/advanced.cpp "$main"
            cp -r oracle/hosts/stubs "$work/source/stubs"
            python3 oracle/hosts/stub_discovery.py "${ORCA_REFERENCE_SOURCE:-$HOME/.local/share/orcaslicer-rs/reference}" "$work/source"
            export ORCA_REFERENCE_UTILS='Http PrintHost OctoPrint CrealityPrint UltiMaker ElegooLink Duet TCPConsole'
            export ORCA_REFERENCE_ORACLE_UNITS=Flashforge.cpp
            args+=(--count 0)
            ;;
        --cloud)
            main="$work/source/cloud.cpp"
            mkdir -p "$work/source"
            cp oracle/hosts/cloud.cpp "$main"
            python3 oracle/hosts/stub_cloud_ui.py "${ORCA_REFERENCE_SOURCE:-$HOME/.local/share/orcaslicer-rs/reference}" "$work/source"
            export ORCA_REFERENCE_UTILS='Http PrintHost'
            export ORCA_REFERENCE_ORACLE_UNITS='SimplyPrint.cpp 3DPrinterOS.cpp OAuthJob.cpp HttpServer.cpp'
            args+=(--count 0)
            ;;
    esac
done
if [[ $record == 1 ]]; then args+=(--fixtures /work/captured.json); fi
oracle/reference_program.sh "$main" "$work/reference-hosts"
taskset -c "$ORCA_REFERENCE_CORES" cargo build -p orca-hosts --example host_replay
docker run --rm --network none --memory 4g --cpuset-cpus "$ORCA_REFERENCE_CORES" --label agent.task=hosts     --add-host simplyprint.io:127.0.0.1 --add-host api.simplyprint.io:127.0.0.1     -u "$(id -u):$(id -g)" -v "$PWD:/project:ro" -v "$work:/work"     -v "$(realpath "$CARGO_TARGET_DIR"):/target:ro" -w /project -e ORCA_HOSTS_TMP=/work -e TZ=UTC     "$ORCA_REFERENCE_IMAGE" python3 oracle/hosts/compare.py --reference /work/reference-hosts     --rust /target/debug/examples/host_replay "${args[@]}"
if [[ $record == 1 ]]; then cp "$work/captured.json" "${ORCA_HOSTS_RECORD_PATH:-oracle/hosts/fixtures.json}"; fi
