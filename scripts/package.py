#!/usr/bin/env python3
"""package.py PROGRAM RESOURCES FOLDER: puts the program and the resources of the original into the layout of its releases.

Gives FOLDER/OrcaSlicer/ for Windows and FOLDER/OrcaSlicer.app for macOS, by the system it runs on. scripts/appimage.sh
packs the one for Linux. Nothing is signed or published."""
import os, plistlib, shutil, subprocess, sys
from pathlib import Path

if len(sys.argv) != 4:
    sys.exit(__doc__)
program, resources, folder = map(Path, sys.argv[1:])
version = next(l.split('"')[1] for l in open(Path(__file__).resolve().parents[1] / 'Cargo.toml') if l.startswith('version'))
if sys.platform == 'win32':
    target = folder / 'OrcaSlicer'
    target.mkdir(parents=True)
    shutil.copy(program, target / 'orca-slicer.exe')
    shutil.copytree(resources, target / 'resources')
elif sys.platform == 'darwin':
    contents = folder / 'OrcaSlicer.app/Contents'
    (contents / 'MacOS').mkdir(parents=True)
    shutil.copy(program, contents / 'MacOS/OrcaSlicer')
    os.chmod(contents / 'MacOS/OrcaSlicer', 0o755)
    shutil.copytree(resources, contents / 'Resources')
    kind = lambda name, icon: {
        'CFBundleTypeExtensions': [name, name.upper()], 'CFBundleTypeIconFile': f'images/{icon}.icns',
        'CFBundleTypeName': name.upper(), 'CFBundleTypeRole': 'Viewer', 'LSHandlerRank': 'Alternate'}
    # src/dev-utils/platform/osx/Info.plist.in
    info = {
        'CFBundleExecutable': 'OrcaSlicer', 'CFBundleName': 'OrcaSlicer', 'CFBundlePackageType': 'APPL',
        'CFBundleIdentifier': 'com.orcaslicer.OrcaSlicer', 'CFBundleIconFile': 'images/OrcaSlicer.icns',
        'CFBundleInfoDictionaryVersion': '6.0', 'CFBundleShortVersionString': version, 'CFBundleVersion': version,
        'CFBundleURLTypes': [{'CFBundleURLName': 'orcasliceropen url',
                              'CFBundleURLSchemes': ['orcasliceropen', 'orcaslicer']}],
        'CFBundleDocumentTypes': [kind('stl', 'stl'), kind('obj', 'OrcaSlicer'), kind('amf', 'OrcaSlicer'),
                                  kind('3mf', 'OrcaSlicer'), kind('gcode', 'gcode')],
        'NSPrincipalClass': 'NSApplication', 'NSHighResolutionCapable': True,
        # Printers in the local network.
        'NSLocalNetworkUsageDescription': 'OrcaSlicer looks for printers in your network.',
    }
    (contents / 'Info.plist').write_bytes(plistlib.dumps(info))
    # Programs for Apple's processors need at least a local signature.
    subprocess.run(['codesign', '--force', '--deep', '--sign', '-', folder / 'OrcaSlicer.app'], check=True)
else:
    sys.exit('Use scripts/appimage.sh')
