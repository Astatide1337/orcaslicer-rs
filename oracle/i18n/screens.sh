#!/usr/bin/env bash
# Usage: screens.sh PROGRAM OUTPUT_DIRECTORY (with resources at ../resources)
set -euo pipefail
program=$(realpath "$1")
out=$(realpath "$2")
mkdir -p "$out"
export VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.json LP_NUM_THREADS=2
unset WAYLAND_DISPLAY
for locale in de_DE zh_CN th_TH; do
    home=$(mktemp -d)
    printf '{"app":{"language":"%s"}}' "$locale" > "$home/OrcaSlicer.conf"
    HOME="$home" XDG_CONFIG_HOME="$home" XDG_RUNTIME_DIR="$home" xvfb-run -n $((1000 + $$ % 50000)) -s '-screen 0 1280x820x24' bash -ec '
        "$1" --datadir "$HOME" &
        app=$!
        trap "kill $app 2>/dev/null || true; wait $app || true" EXIT
        sleep 6
        kill -0 "$app"
        import -window root "$2"
    ' bash "$program" "$out/$locale.png"
    rm -rf -- "$home"
done
