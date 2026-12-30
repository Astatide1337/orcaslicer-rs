#!/usr/bin/env python3
"""Checks that each message of the pre-print checks is one of the original's, and its kind."""
import os, re, sys
from pathlib import Path

root = Path(os.environ.get('ORCA_REFERENCE_SOURCE', Path.home() / '.local/share/orcaslicer-rs/reference')) / 'src/slic3r/GUI'
checker = (root / 'PrePrintChecker.cpp').read_text() + (root / 'SelectMachine.cpp').read_text()
nozzles = (root / 'DeviceCore/DevNozzleSystem.cpp').read_text()
def literals(text):
    # Adjacent C++ strings belong together.
    for whole in re.findall(r'_L\(\s*((?:"(?:[^"\\]|\\.)*"\s*)+)\)', text):
        yield ''.join(re.findall(r'"((?:[^"\\]|\\.)*)"', whole))
known = set(literals(checker + nozzles))
source = Path('crates/device/src/preprint.rs').read_text() + Path('crates/device/src/readiness.rs').read_text()
source += Path('crates/device/src/rack_mapping.rs').read_text().split('impl TrackSwitchIssue')[1].split('\n}\n')[0]
source = re.sub(r'\\\n\s*', '', re.sub(r'//.*', '', source))
ours = {s for s in re.findall(r'"((?:[^"\\\n]|\\.)*)"', source) if ' ' in s and re.search('[a-z]{3}', s) and '{diameter' not in s}
ours -= {'Bambu Lab '}
missing = sorted(ours - known)
print(len(ours), 'messages,', len(missing), 'not in the original')
for text in missing: print('  ', text)
sys.exit(bool(missing or len(ours) < 55))
