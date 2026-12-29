"""Compare all shipped and test models of a given format, recording process failures separately."""
import subprocess
import sys
from collections import Counter
from compare import dump, ref, rust

cpp, mode = sys.argv[1:]
extensions = {'.step', '.stp'} if mode == 'step' else {'.' + mode}
paths = sorted(p for root in [ref / 'resources', ref / 'tests/data']
               for p in root.rglob('*') if p.suffix.lower() in extensions)
assert paths
counts = Counter()
for path in paths:
    try:
        a, b = (dump(exe, path, mode) for exe in (cpp, rust))
        result = 'different' if a != b else 'both_failed' if a.startswith(b'@error') else 'same'
        print(result, a.count(b'@f '), b.count(b'@f '), path)
    except (AssertionError, subprocess.SubprocessError) as ex:
        result = 'process_failure'
        print(result, ex, path)
    counts[result] += 1
print(len(paths), dict(counts))
sys.exit(bool(counts['different'] or counts['process_failure']))
