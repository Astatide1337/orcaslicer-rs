#!/usr/bin/env bash
# official.sh DIR: unpacks the official release for this system into DIR and writes the path of its program to DIR/program.
set -euo pipefail
mkdir -p "$1"; cd "$1"
fetch() { # NAME SHA256
    gh release download v2.5.5 -R OrcaSlicer/OrcaSlicer -p "$1"
    echo "$2  $1" > sum
    if command -v sha256sum > /dev/null; then sha256sum -c sum; else shasum -a 256 -c sum; fi
}
case "$(uname -s)-$(uname -m)" in
    Linux-x86_64)
        file=OrcaSlicer_Linux_AppImage_Ubuntu2404_V2.5.5.AppImage sum=9b54233d2d9bea7f670a5a80db4b4c27c8368e9f07950832caf476ea811586d6 ;;
    Linux-aarch64)
        file=OrcaSlicer_Linux_AppImage_Ubuntu2404_aarch64_V2.5.5.AppImage sum=7ab490c9a528a418dfbc894c34e933bf6d0678f3277bfc2f313d81507b1c1367 ;;
    Darwin-*)
        file=OrcaSlicer_Mac_universal_V2.5.5.dmg sum=ff1657329ed3492f3e4f55812a50257c74f2988c6fdfcecebb7f4fd07b2ae24c ;;
    *)
        file=OrcaSlicer_Windows_V2.5.5_x64_portable.zip sum=19c4abb7d29fc779bdd40c5cd3c2e2ec4b9f02dec4ca3f14325f6677e58a4a3e ;;
esac
fetch "$file" "$sum"
case "$file" in
    *.AppImage)
        chmod +x "$file"
        "./$file" --appimage-extract > /dev/null
        # The program needs these even without a window.
        sudo apt-get update -qq
        sudo apt-get install -qq -y libwebkit2gtk-4.1-0 libgstreamer-plugins-base1.0-0 libglu1-mesa libegl1 libopengl0 libsm6 > /dev/null
        program=$PWD/squashfs-root/AppRun ;;
    *.dmg)
        hdiutil attach -nobrowse -readonly -mountpoint volume "$file" > /dev/null
        cp -R volume/OrcaSlicer.app .
        hdiutil detach volume > /dev/null
        program=$PWD/OrcaSlicer.app/Contents/MacOS/OrcaSlicer ;;
    *.zip)
        7z x -y "$file" > /dev/null
        program=$(cygpath -m "$(find "$PWD" -name orca-slicer.exe | head -1)") ;;
esac
rm "$file"
echo "$program" > program
cat program
