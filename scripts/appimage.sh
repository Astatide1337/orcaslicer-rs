#!/usr/bin/env bash
# build_appimage.sh.in layout. No registration, signing or publication.
# scripts/appimage.sh PROGRAM RESOURCES OUTPUT.AppImage
set -euo pipefail
program=$(realpath "$1")
resources=$(realpath "$2")
output=$(realpath -m "$3")
test -x "$program"
test -f "$resources/images/OrcaSlicer_192px.png"
test ! -e "$output"
root=$(mktemp -d)
trap 'rm -rf -- "$root"' EXIT
dir=$root/OrcaSlicer.AppDir
mkdir -p "$dir"/{usr/share/{applications,icons/hicolor/192x192/apps},bin}
install -m755 "$program" "$dir/bin/orca-slicer"
cp -a "$resources" "$dir/resources"
chmod -R a+rX "$dir/resources"
install -m644 "$resources/images/OrcaSlicer_192px.png" "$dir/OrcaSlicer.png"
cp "$dir/OrcaSlicer.png" "$dir/usr/share/icons/hicolor/192x192/apps/"
desktop=com.orcaslicer.OrcaSlicer.desktop
install -m644 "$(dirname "$0")/$desktop" "$dir/usr/share/applications/$desktop"
sed 's/^Exec=orca-slicer /Exec=AppRun /' "$dir/usr/share/applications/$desktop" >"$dir/$desktop"
ln -s bin/orca-slicer "$dir/AppRun"
export ARCH=${ARCH:-$(uname -m)}
"${APPIMAGETOOL:-appimagetool}" --appimage-extract-and-run --mksquashfs-opt -processors --mksquashfs-opt 2 "$dir" "$output"
