#!/usr/bin/env bash
# Fetch, verify or build the immutable upstream reference (docs/DECISIONS.md, section 1).
set -euo pipefail
commit=3c88cf761ea11187b6b7fb48b2e0dd85ddf8a49a
sha=9b54233d2d9bea7f670a5a80db4b4c27c8368e9f07950832caf476ea811586d6
url=https://github.com/OrcaSlicer/OrcaSlicer
root=${ORCA_ROOT:-$HOME/.local/share/orcaslicer-rs}
mkdir -p "$root/release"
verify() {
  [ "$(git -C "$root/reference" rev-parse HEAD)" = "$commit" ]
  [ -z "$(git -C "$root/reference" status --porcelain)" ]
  echo "$sha  $root/release/orca.AppImage" | sha256sum -c -
}
case ${1:-verify} in
fetch)
  [ -d "$root/reference" ] || git clone --depth 1 --branch v2.5.5 "$url" "$root/reference"
  [ -f "$root/release/orca.AppImage" ] || curl -fsSL -o "$root/release/orca.AppImage" \
    "$url/releases/download/v2.5.5/OrcaSlicer_Linux_AppImage_Ubuntu2404_V2.5.5.AppImage"
  verify
  chmod +x "$root/release/orca.AppImage"
  (cd "$root/release" && [ -d squashfs-root ] || ./orca.AppImage --appimage-extract >/dev/null)
  ;;
build) # Takes over an hour. Uses upstream's container recipe and CI flags in a separate clone.
  verify
  [ -d "$root/refbuild" ] || git clone "$root/reference" "$root/refbuild"
  git -C "$root/refbuild" checkout -q "$commit"
  (cd "$root/refbuild" && ./build_linux.sh -g -dstrlL -j "${JOBS:-12}" -J 3)
  ;;
verify) verify ;;
*) echo "usage: $0 fetch|verify|build" >&2; exit 2 ;;
esac
